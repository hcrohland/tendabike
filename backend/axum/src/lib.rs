//! This file contains the implementation of the presentation layer of the Tendabike server using the Axum framework.
//!
//! The presentation layer is responsible for handling HTTP requests and responses, and for translating them into
//! actions that the application layer can understand. The Axum framework is used to implement the presentation layer.
//!
//! The web layer is a dumb presentation layer (ADR-0007, executable spec
//! #558 §7): the state and every handler carry the app's domain service as
//! `Arc<dyn DomainService>` (the exec-owned surface), and the concrete adapter
//! (the `tb_exec::Registry` over the database pool) is injected at the
//! composition root. It names the trait, never a seam type — but it did
//! choose a `PostgresStore` for its sessions, so [`start`] also takes the
//! postgres connection (the `PgPool` the caller built its store from), and it
//! owns its own logging subscriber: the composition root wires the concrete
//! crates, not the crate-internal details.
//!
//! This file defines the `start` function, which is the entry point for the presentation layer. It takes the
//! domain service handle, the provider service, an [`AxumConfig`] (the CSRF
//! secret, the static files path, and the bind address as raw strings, plus
//! the public domain and the provider credentials), and the `PgPool` for the
//! session store. It composes the provider's redirect and webhook URLs from
//! the domain, initializes the provider crate's client statics (logging the
//! webhook URL per enabled provider), sets up the necessary components for
//! the presentation layer, such as the router and the middleware, and starts
//! the server.
//!
//! This file also contains the definitions of various modules that implement the endpoints for the different resources
//! of the Tendabike server, such as users, parts, attachments, activities, and Strava integration.

#![warn(unreachable_pub)]
//!

#![forbid(unsafe_code)]

use std::sync::Arc;

use anyhow::Context;
use axum::{Router, routing::get};
use sqlx::PgPool;
use tb_domain::TbResult;
use tb_exec::{DomainService, HEARTBEAT_INTERVAL};
use tb_provider::Provider;
use tb_provider::ProviderService;
use tower_sessions::{ExpiredDeletion, SessionManagerLayer};
use tower_sessions_sqlx_store::PostgresStore;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

/// The web layer's configuration: the CSRF secret (hex-encoded; `None`
/// generates a random key and warns), the static files directory, and the
/// bind address, all as raw strings — `start` does the parsing
/// (`Path::canonicalize`, `SocketAddr::parse`) internally. It also carries the
/// public domain (defaulted to the local-dev host by the composition root) and
/// the provider credentials, from which `start` assembles the
/// `tb_provider::ProviderConfig` and calls `tb_provider::init`, plus the
/// log filter (the config's `RUST_LOG`; the subscriber prefers a RUST_LOG
/// environment variable and falls back to it).
#[derive(Debug, Clone)]
pub struct AxumConfig {
    pub csrf_secret: Option<String>,
    pub static_www: String,
    pub bind_addr: String,
    pub domainname: String,
    pub strava_client_id: Option<String>,
    pub strava_client_secret: Option<String>,
    pub icu_client_id: Option<String>,
    pub icu_client_secret: Option<String>,
    pub icu_webhook_secret: String,
    pub log_filter: Option<String>,
}

/// The tracing filter selection: a RUST_LOG environment filter wins, then
/// the config's filter, then the default. An unparsable directive is
/// skipped, falling through to the next source.
fn select_log_filter(env_filter: Option<&str>, config_filter: Option<&str>) -> EnvFilter {
    env_filter
        .and_then(|directive| EnvFilter::try_new(directive).ok())
        .or_else(|| config_filter.and_then(|directive| EnvFilter::try_new(directive).ok()))
        .unwrap_or_else(|| "debug".into())
}

mod admin;

#[cfg(feature = "dev")]
pub mod dev;

mod domain;

mod icu;

mod provider;

mod source;

mod session;
use session::{AxumAdmin, RequestSession};

mod strava;

mod appstate;
use appstate::AppState;

mod error;
use error::ApiResult;

mod oauth_common;

mod provider_urls;

mod stream;

/// The offline gate: the instance runs offline iff the
/// enabled provider set is empty (ADR-0016). A proper subset is a normal
/// mode and never trips the gate. Gated out of dev builds: the `dev`
/// feature blanks the credentials at startup, so the offline state is the
/// build's contract, not a condition to warn about.
#[cfg(not(feature = "dev"))]
fn is_offline() -> bool {
    tb_provider::enabled_providers().is_empty()
}

/// The startup offline warning: once at startup, when the
/// instance runs offline (no enabled providers), log an error naming the
/// fix. A configured subset is a normal mode and logs nothing.
#[cfg(not(feature = "dev"))]
fn warn_if_offline() {
    if is_offline() {
        tracing::error!(
            "No activity providers are configured; the instance is running offline. Set STRAVA_CLIENT_ID or ICU_CLIENT_ID to enable activity sync."
        );
    }
}

/// The dev build's credential blanking (`dev` feature): the dev build runs
/// offline unconditionally, so `start` strips the provider credentials
/// before `tb_provider::init` — the enablement rule (ADR-0016) then derives
/// an empty enabled set from the blanked config. Returns the wire values of
/// the providers whose credentials were ignored, for the startup warning.
#[cfg(feature = "dev")]
fn blank_dev_credentials(config: &mut tb_provider::ProviderConfig) -> Vec<&str> {
    let ignored: Vec<&str> = [
        (config.strava_client_id.is_some(), Provider::Strava),
        (config.icu_client_id.is_some(), Provider::Icu),
    ]
    .into_iter()
    .filter(|(set, _)| *set)
    .map(|(_, provider)| provider.wire_value())
    .collect();
    config.strava_client_id = None;
    config.strava_client_secret = None;
    config.icu_client_id = None;
    config.icu_client_secret = None;
    ignored
}

/// The web router over the app state: every route (including the dev-login
/// route, nested at `/dev` by the `dev` feature) is mounted on the shared
/// `AppState`.
fn routes(app_state: AppState, static_path: Option<std::path::PathBuf>) -> Router {
    let mut router = Router::new()
        .nest("/api", domain::router())
        // The provider routes (spec #1131): the provider availability list
        // (ADR-0016) and the onboarding direct ops (ADR-0022) — they
        // forward to the provider service; the domain stores no onboarding
        // state.
        .nest("/api", provider::router())
        .nest("/admin", admin::router())
        .nest("/source", source::router())
        .route("/logout", get(oauth_common::logout))
        .nest(Provider::Strava.route_prefix().as_str(), strava::router())
        .nest(Provider::Icu.route_prefix().as_str(), icu::router());

    #[cfg(feature = "dev")]
    {
        // The dev-login route (the dev build runs offline unconditionally);
        // absent from any production build.
        router = router.nest("/dev", dev::router());
    }

    if let Some(path) = static_path {
        let fallback_file = path.join("200.html");
        let static_service = tower_http::services::ServeDir::new(&path)
            .fallback(tower_http::services::ServeFile::new(fallback_file));
        let content_service = tower_http::services::ServeDir::new(path.join("content"));
        router = router
            .nest_service("/content", content_service)
            .fallback_service(static_service);
    }

    router.with_state(app_state)
}

pub async fn start(
    domain: Arc<dyn DomainService>,
    provider: Arc<dyn ProviderService>,
    config: AxumConfig,
    pool: PgPool,
) -> TbResult<()> {
    // Initialize the CSRF key from the config (before any request handler
    // can use it).
    crate::oauth_common::init_csrf_key(&config.csrf_secret);

    // The logging subscriber lives with the web layer it logs (the
    // composition root owns process setup, not crate-internal wiring).
    tracing_subscriber::registry()
        .with(select_log_filter(
            std::env::var("RUST_LOG").ok().as_deref(),
            config.log_filter.as_deref(),
        ))
        .with(tracing_subscriber::fmt::layer())
        .init();

    // Compose the provider's redirect and webhook URLs from the public domain,
    // assemble the provider config, and initialize the provider crate's client
    // statics — before the startup offline/dev log (below), so the OAuth
    // `redirect_uri` and the enabled-set derivation are in place before any
    // request.
    let redirects = provider_urls::redirect_urls(&config.domainname);
    let webhooks = provider_urls::webhook_urls(&config.domainname);
    let provider_config = tb_provider::ProviderConfig {
        strava_client_id: config.strava_client_id,
        strava_client_secret: config.strava_client_secret,
        strava_redirect_url: redirects.strava,
        icu_client_id: config.icu_client_id,
        icu_client_secret: config.icu_client_secret,
        icu_redirect_url: redirects.icu,
        icu_webhook_secret: config.icu_webhook_secret,
    };
    #[cfg(feature = "dev")]
    let provider_config = {
        // The dev build runs offline unconditionally: blank the credentials
        // so the enablement rule (ADR-0016) derives an empty enabled set,
        // naming what was ignored.
        let mut blanked = provider_config;
        let ignored = blank_dev_credentials(&mut blanked);
        if !ignored.is_empty() {
            tracing::warn!(
                "dev build: ignoring configured {} provider credentials — the dev build runs offline",
                ignored.join(", ")
            );
        }
        blanked
    };
    tb_provider::init(provider_config);

    // Log the webhook URL at INFO, one line per enabled provider (a disabled
    // provider — its client id unset — yields no line).
    for provider in tb_provider::enabled_providers() {
        let url = match provider {
            Provider::Strava => &webhooks.strava,
            Provider::Icu => &webhooks.icu,
        };
        tracing::info!("{} webhook URL: {url}", provider.wire_value());
    }

    let app_state = AppState::new(domain, provider, HEARTBEAT_INTERVAL);

    // Parse the config's raw strings into their typed forms.
    let path = std::path::Path::new(&config.static_www)
        .canonicalize()
        .unwrap_or_else(|_| panic!("STATIC_WWW path {} does not exist", config.static_www));
    let addr: std::net::SocketAddr = config
        .bind_addr
        .parse()
        .unwrap_or_else(|_| panic!("BIND_ADDR '{}' could not be parsed", config.bind_addr));

    // The web layer chose a `PostgresStore` for its sessions, so the
    // caller hands over the postgres connection — the same pool the
    // domain service's registry was built from.
    let session_store = PostgresStore::new(pool);

    session_store
        .migrate()
        .await
        .context("Session store migration")?;

    let deletion_task = tokio::task::spawn(
        session_store
            .clone()
            .continuously_delete_expired(tokio::time::Duration::from_secs(600)),
    );

    let session_layer = SessionManagerLayer::new(session_store)
        .with_expiry(tower_sessions::Expiry::OnInactivity(time::Duration::days(
            10,
        )))
        .with_secure(false);

    let app = routes(app_state, Some(path));

    let app = app
        .layer(tower_http::trace::TraceLayer::new_for_http())
        .layer(tower_http::compression::CompressionLayer::new())
        .layer(session_layer);

    tracing::debug!("listening on {}", addr);

    // Once at startup: in a dev build the offline state is the contract (the
    // `dev` feature forces the enabled set empty), so log the dev server's
    // state; otherwise warn when the instance runs offline (no enabled
    // providers) — a configured subset is a normal mode.
    #[cfg(feature = "dev")]
    tracing::info!(
        "dev build: running offline (providers disabled) — authenticate via GET /dev/login"
    );
    #[cfg(not(feature = "dev"))]
    warn_if_offline();

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .context("Binding address")?;

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal(deletion_task.abort_handle()))
        .await
        .context("Main server")?;

    deletion_task.await.ok();
    Ok(())
}

async fn shutdown_signal(deletion_task_abort_handle: tokio::task::AbortHandle) {
    use tokio::signal;
    let ctrl_c = async {
        signal::ctrl_c()
            .await
            .expect("failed to install Ctrl+C handler");
    };

    #[cfg(unix)]
    let terminate = async {
        signal::unix::signal(signal::unix::SignalKind::terminate())
            .expect("failed to install signal handler")
            .recv()
            .await;
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => { deletion_task_abort_handle.abort() },
        _ = terminate => { deletion_task_abort_handle.abort() },
    }
}

#[cfg(test)]
mod lib_tests;
