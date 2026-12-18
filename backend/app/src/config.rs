//! Startup configuration: the YAML config files in, the flat key/value
//! map out (a nested section flattens into dotted keys, e.g.
//! `strava.client_id`), and the concrete config the crates consume
//! resolved from it.
//!
//! The files are the only source for app configuration. Resolution
//! (lowest → highest): the chosen `config/<name>.yaml` (required) → the
//! sibling `<name>.secrets.yaml` (optional; any key may live there and
//! overrides the config file).
//!
//! Every key is resolved here, with one exception the web layer applies:
//! its subscriber prefers a `RUST_LOG` environment variable over the
//! config's value. The keys: the database URL and the web layer's config —
//! a `tb_axum::AxumConfig`
//! carrying the public domain (`DOMAINNAME`, the single source for both
//! providers' redirect and webhook callback URLs), the provider
//! credentials, the CSRF secret, the static files path, the bind address,
//! and the log filter.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, bail};

use tb_axum::AxumConfig;

/// The resolved configuration: one flat key/value map. The keys are the
/// config-file names the consumers read — a top-level key, or a dotted
/// path for a nested section (`strava.client_id`); every value is its
/// scalar's string form.
type Config = HashMap<String, String>;

/// Reads one config file into a flat key/value map: a nested map flattens
/// into dotted keys (`strava.client_id`), so a provider section carries its
/// own credentials; every leaf must be a scalar (numbers and booleans
/// arrive as their string form), a list fails, naming the key, and an empty
/// leaf (a YAML null) fails too, naming the (possibly dotted) key.
fn read_file(path: &Path) -> anyhow::Result<Config> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("could not read the config file {}", path.display()))?;
    let values: HashMap<String, yaml_serde::Value> = yaml_serde::from_str(&text)
        .with_context(|| format!("{} is not valid YAML", path.display()))?;
    let mut config = Config::new();
    for (key, value) in values {
        flatten(path, &key, &value, &mut config)?;
    }
    Ok(config)
}

/// Flattens one config value into `config`: a mapping recurses, joining the
/// keys with dots (`strava` + `client_id` → `strava.client_id`); a scalar
/// leaf inserts under the joined key; a null or a list fails, naming the
/// joined key.
fn flatten(
    path: &Path,
    key: &str,
    value: &yaml_serde::Value,
    config: &mut Config,
) -> anyhow::Result<()> {
    match value {
        yaml_serde::Value::Mapping(mapping) => {
            for (sub, sub_value) in mapping {
                let sub = sub.as_str().with_context(|| {
                    format!(
                        "{}: config key {key} carries a non-string key in its section",
                        path.display()
                    )
                })?;
                flatten(path, &format!("{key}.{sub}"), sub_value, config)?;
            }
        }
        yaml_serde::Value::String(value) => {
            config.insert(key.to_string(), value.clone());
        }
        yaml_serde::Value::Number(value) => {
            config.insert(key.to_string(), value.to_string());
        }
        yaml_serde::Value::Bool(value) => {
            config.insert(key.to_string(), value.to_string());
        }
        yaml_serde::Value::Null => bail!(
            "{}: config key {key} is empty — it must carry a value",
            path.display()
        ),
        _ => bail!(
            "{}: config key {key} must carry a scalar value, not a list",
            path.display()
        ),
    }
    Ok(())
}

/// The explicitly selected config file path from the argument slice and
/// the environment, or `None` when neither names one: a `--config <path>`
/// (or `--config=<path>`) argument wins, then the `TB_CONFIG` variable
/// (the variable names the file, it carries no config).
fn selected_from(args: &[String], config_var: Option<String>) -> Option<std::path::PathBuf> {
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if let Some(path) = arg.strip_prefix("--config=") {
            return Some(std::path::PathBuf::from(path));
        }
        if arg == "--config"
            && let Some(path) = args.next()
        {
            return Some(std::path::PathBuf::from(path));
        }
    }
    config_var.map(std::path::PathBuf::from)
}

/// The config file path this consumer resolves: the `--config` argument,
/// the `TB_CONFIG` variable, or the given default.
fn select(default: &Path) -> std::path::PathBuf {
    selected_path().unwrap_or_else(|| default.to_path_buf())
}

/// The config file the caller explicitly selected — the `--config` argument
/// or the `TB_CONFIG` variable — or `None` when neither names one.
fn selected_path() -> Option<std::path::PathBuf> {
    selected_from(
        &std::env::args().collect::<Vec<_>>(),
        std::env::var("TB_CONFIG").ok(),
    )
}

/// The production-DB guard: it applies only when the active config file is
/// named exactly `dev.yaml` — the guard keys on that one literal filename,
/// no other config name (e.g. `local.yaml`) is guarded. Whenever it
/// applies, the resolved `DATABASE_URL` is compared against the production
/// config at `prod_path` (the repository's `config/config.yaml`,
/// secrets-merged); any match aborts — a non-production config must never
/// point at the production database. When `prod_path` is absent the guard
/// is skipped (there is nothing to compare against).
fn production_guard(config_path: &Path, config: &Config, prod_path: &Path) -> anyhow::Result<()> {
    let name = config_path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    if name != "dev.yaml" {
        return Ok(());
    }
    if !prod_path.exists() {
        return Ok(());
    }
    let prod = load_file(prod_path)?;
    if let (Some(value), Some(prod_value)) = (config.get("DATABASE_URL"), prod.get("DATABASE_URL"))
        && value == prod_value
    {
        bail!(
            "the active config {} points at the production database \
             (DATABASE_URL = {value}) — refusing to run against it",
            config_path.display()
        );
    }
    Ok(())
}

/// The optional secrets file for a config file: its sibling with the
/// extension swapped to `.secrets.yaml` (`dev.yaml` → `dev.secrets.yaml`).
fn secrets_path(config_path: &Path) -> anyhow::Result<std::path::PathBuf> {
    let stem = config_path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .with_context(|| {
            format!(
                "the config file path {} has no usable file name",
                config_path.display()
            )
        })?;
    Ok(config_path.with_file_name(format!("{stem}.secrets.yaml")))
}

/// Loads the config file at the given path — no selection, no guard: the
/// read of one file as it stands — then merges the sibling secrets file
/// (`<stem>.secrets.yaml`) when it exists; any key may live there and
/// overrides the config file. A missing config file fails fast with a clear
/// error; a missing secrets file is fine (it is optional).
fn load_file(config_path: &Path) -> anyhow::Result<Config> {
    let mut config = read_file(config_path)?;
    let secrets = secrets_path(config_path)?;
    if secrets.exists() {
        for (key, value) in read_file(&secrets)? {
            config.insert(key, value);
        }
    }
    Ok(config)
}

/// The resolved instance configuration: the database URL and the web layer's
/// config (a `tb_axum::AxumConfig` — the public domain, the provider
/// credentials, the CSRF secret, the static files path, the bind address,
/// and the log filter).
#[derive(Debug, Clone)]
pub(crate) struct AppConfig {
    pub(crate) database_url: String,
    pub(crate) axum: AxumConfig,
}

/// Resolves the full instance configuration from the loaded config file's
/// key/value map.
fn from_config(config: &Config) -> AppConfig {
    // The database URL defaults to the local development database.
    let database_url = config
        .get("DATABASE_URL")
        .cloned()
        .unwrap_or_else(|| "postgres://localhost/tendabike".to_string());

    // The providers' credentials are optional (ADR-0016): a missing client
    // id disables the provider (a graceful freeze), it does not panic the
    // startup.
    let axum = AxumConfig {
        csrf_secret: config.get("CSRF_SECRET").cloned(),
        // The default is the working directory's `assets` — where the
        // Docker image carries the frontend build; a config file that
        // wants another location (the repo's `frontend/build` in dev)
        // sets the key.
        static_www: config
            .get("STATIC_WWW")
            .cloned()
            .unwrap_or_else(|| "assets".to_string()),
        bind_addr: config
            .get("BIND_ADDR")
            .cloned()
            .unwrap_or_else(|| "127.0.0.1:8000".to_string()),
        // The public domain defaults to the local-dev host: `DOMAINNAME` is
        // the single source for both providers' callback URLs.
        domainname: config
            .get("DOMAINNAME")
            .cloned()
            .unwrap_or_else(|| "localhost:8000".to_string()),
        strava_client_id: config.get("strava.client_id").cloned(),
        strava_client_secret: config.get("strava.client_secret").cloned(),
        icu_client_id: config.get("icu.client_id").cloned(),
        icu_client_secret: config.get("icu.client_secret").cloned(),
        icu_webhook_secret: config
            .get("icu.webhook_secret")
            .cloned()
            .unwrap_or_default(),
        // The tracing filter (the `RUST_LOG` syntax): the web layer's
        // subscriber prefers a RUST_LOG environment variable and falls
        // back to this, then to its own default.
        log_filter: config.get("RUST_LOG").cloned(),
    };

    AppConfig { database_url, axum }
}

/// The `config/` directory, relative to the current working directory — the
/// checkout root in development, the work directory in a deploy.
fn config_dir() -> std::path::PathBuf {
    std::path::PathBuf::from("config")
}

/// The production config path — `config/config.yaml`: the default the
/// selection falls back to, and the guard's comparison target.
fn production_config_path() -> std::path::PathBuf {
    config_dir().join("config.yaml")
}

/// Selects the config file (the `--config` argument, the `TB_CONFIG`
/// variable, or the given default), loads it, and applies the
/// production-DB guard against the repository's `config/config.yaml` in
/// one step: the composition every entry point performs.
fn load_selected(default: &Path) -> anyhow::Result<Config> {
    let path = select(default);
    let config = load_file(&path)?;
    production_guard(&path, &config, &production_config_path())?;
    Ok(config)
}

/// Loads the chosen config file (see [`load_selected`]: the `--config`
/// argument, `TB_CONFIG`, or `config/config.yaml`, with the sibling
/// secrets file merged and the production-DB guard applied) and resolves
/// it into the instance configuration.
pub(crate) fn load() -> anyhow::Result<AppConfig> {
    let config = load_selected(&production_config_path())?;
    Ok(from_config(&config))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    /// A fresh scratch directory under the system temp dir, unique per
    /// call, so parallel tests never share config files.
    fn scratch_dir(tag: &str) -> std::path::PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "tb_app_config_test_{tag}_{}_{}",
            std::process::id(),
            n
        ));
        fs::create_dir_all(&dir).expect("scratch dir");
        dir
    }

    // --- load_file ----------------------------------------------------------

    #[test]
    fn load_reads_a_flat_yaml_map() {
        let dir = scratch_dir("load");
        let path = dir.join("dev.yaml");
        fs::write(
            &path,
            "DATABASE_URL: postgres://localhost/tendabike\nRUST_LOG: debug\n",
        )
        .unwrap();

        let config = load_file(&path).expect("the config file loads");
        assert_eq!(
            config.get("DATABASE_URL").map(String::as_str),
            Some("postgres://localhost/tendabike")
        );
    }

    #[test]
    fn secrets_file_overrides_the_config_file() {
        let dir = scratch_dir("secrets");
        let path = dir.join("dev.yaml");
        fs::write(
            &path,
            "DATABASE_URL: postgres://localhost/tendabike\nDOMAINNAME: localhost:8000\n",
        )
        .unwrap();
        fs::write(
            dir.join("dev.secrets.yaml"),
            "DATABASE_URL: postgres://user:pw@host/tendabike\n",
        )
        .unwrap();

        let config = load_file(&path).expect("the config file loads");
        assert_eq!(
            config.get("DATABASE_URL").map(String::as_str),
            Some("postgres://user:pw@host/tendabike"),
            "the secrets file overrides the config file"
        );
        assert_eq!(
            config.get("DOMAINNAME").map(String::as_str),
            Some("localhost:8000"),
            "keys the secrets file does not carry survive"
        );
    }

    #[test]
    fn missing_config_file_fails_with_a_clear_error() {
        let dir = scratch_dir("missing");
        let err = load_file(&dir.join("nope.yaml")).expect_err("a missing file fails");
        let msg = err.to_string();
        assert!(msg.contains("nope.yaml"), "names the file: {msg}");
    }

    #[test]
    fn list_value_fails_naming_the_key() {
        let dir = scratch_dir("list");
        let path = dir.join("dev.yaml");
        fs::write(&path, "PROVIDERS:\n  - strava\n  - icu\n").unwrap();

        let err = load_file(&path).expect_err("a list fails");
        let msg = err.to_string();
        assert!(msg.contains("PROVIDERS"), "names the key: {msg}");
    }

    #[test]
    fn nested_sections_flatten_into_dotted_keys() {
        let dir = scratch_dir("flatten");
        let path = dir.join("dev.yaml");
        fs::write(
            &path,
            "RUST_LOG: debug\nstrava:\n  client_id: sid\n  client_secret: ssec\n",
        )
        .unwrap();

        let config = load_file(&path).expect("the config file loads");
        assert_eq!(
            config.get("strava.client_id").map(String::as_str),
            Some("sid")
        );
        assert_eq!(
            config.get("strava.client_secret").map(String::as_str),
            Some("ssec")
        );
        assert_eq!(
            config.get("RUST_LOG").map(String::as_str),
            Some("debug"),
            "top-level keys survive"
        );
        assert!(
            !config.contains_key("strava"),
            "the section itself is not a key"
        );
    }

    #[test]
    fn empty_value_fails_naming_the_key() {
        let dir = scratch_dir("empty");
        let path = dir.join("dev.yaml");
        fs::write(&path, "DATABASE_URL:\nBIND_ADDR: 127.0.0.1:8000\n").unwrap();

        let err = load_file(&path).expect_err("an empty value fails");
        let msg = err.to_string();
        assert!(msg.contains("DATABASE_URL"), "names the key: {msg}");
        assert!(msg.contains("empty"), "explains the case: {msg}");
    }

    // --- production_guard ---------------------------------------------------

    /// A production config in its own directory — the guard compares
    /// against the production path it is given, wherever the selected
    /// config file lives.
    fn prod_config(dir: &Path, tag: &str) -> std::path::PathBuf {
        let prod_dir = dir.join(format!("prod_config_{tag}"));
        fs::create_dir_all(&prod_dir).unwrap();
        prod_dir.join("config.yaml")
    }

    #[test]
    fn guard_aborts_when_dev_config_matches_the_production_database() {
        let dir = scratch_dir("guard_dev");
        let prod = prod_config(&dir, "dev");
        fs::write(
            &prod,
            "DATABASE_URL: postgres://prod.example.com/tendabike\n",
        )
        .unwrap();
        let dev = dir.join("dev.yaml");
        fs::write(
            &dev,
            "DATABASE_URL: postgres://prod.example.com/tendabike\n",
        )
        .unwrap();
        let config = load_file(&dev).unwrap();

        let err = production_guard(&dev, &config, &prod).expect_err("the match aborts");
        assert!(
            err.to_string()
                .contains("postgres://prod.example.com/tendabike"),
            "names the URL: {err}"
        );
    }

    #[test]
    fn guard_passes_a_distinct_dev_database() {
        let dir = scratch_dir("guard_ok");
        let prod = prod_config(&dir, "ok");
        fs::write(
            &prod,
            "DATABASE_URL: postgres://prod.example.com/tendabike\n",
        )
        .unwrap();
        let dev = dir.join("dev.yaml");
        fs::write(&dev, "DATABASE_URL: postgres://localhost/tendabike\n").unwrap();
        let config = load_file(&dev).unwrap();

        production_guard(&dev, &config, &prod).expect("a distinct database passes");
    }

    #[test]
    fn guard_skips_when_the_production_config_is_absent() {
        let dir = scratch_dir("guard_no_prod");
        let prod = dir.join("no-such-config.yaml");
        let dev = dir.join("dev.yaml");
        fs::write(&dev, "DATABASE_URL: postgres://localhost/tendabike\n").unwrap();
        let config = load_file(&dev).unwrap();

        production_guard(&dev, &config, &prod).expect("an absent production config means no guard");
    }

    #[test]
    fn guard_skips_the_production_config_itself() {
        let dir = scratch_dir("guard_prod");
        let prod = prod_config(&dir, "itself");
        fs::write(
            &prod,
            "DATABASE_URL: postgres://prod.example.com/tendabike\n",
        )
        .unwrap();
        let config = load_file(&prod).unwrap();

        production_guard(&prod, &config, &prod).expect("the production config is never guarded");
    }

    // --- selected_from -------------------------------------------------------

    #[test]
    fn select_prefers_the_config_flag() {
        let args = vec![
            "bin".to_string(),
            "--config".to_string(),
            "custom.yaml".to_string(),
        ];
        assert_eq!(
            selected_from(&args, None),
            Some(std::path::PathBuf::from("custom.yaml"))
        );
        let args = vec!["bin".to_string(), "--config=inline.yaml".to_string()];
        assert_eq!(
            selected_from(&args, Some("env.yaml".into())),
            Some(std::path::PathBuf::from("inline.yaml")),
            "the flag wins over the variable"
        );
    }

    #[test]
    fn select_falls_back_to_the_variable_then_none() {
        assert_eq!(
            selected_from(&["bin".to_string()], Some("env.yaml".into())),
            Some(std::path::PathBuf::from("env.yaml"))
        );
        assert_eq!(selected_from(&["bin".to_string()], None), None);
    }

    // --- instance resolution -------------------------------------------------

    fn config(pairs: &[(&str, &str)]) -> Config {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn resolves_every_key_from_the_file_map() {
        let app_config = from_config(&config(&[
            ("DATABASE_URL", "postgres://db/tendabike"),
            ("BIND_ADDR", "0.0.0.0:9000"),
            ("STATIC_WWW", "/srv/www"),
            ("CSRF_SECRET", "00ff"),
            ("DOMAINNAME", "tendabike.example.com"),
            ("strava.client_id", "sid"),
            ("strava.client_secret", "ssec"),
            ("icu.client_id", "iid"),
            ("icu.client_secret", "isec"),
            ("icu.webhook_secret", "hook"),
            ("RUST_LOG", "debug"),
        ]));
        assert_eq!(app_config.database_url, "postgres://db/tendabike");
        assert_eq!(app_config.axum.bind_addr, "0.0.0.0:9000");
        assert_eq!(app_config.axum.static_www, "/srv/www");
        assert_eq!(app_config.axum.csrf_secret.as_deref(), Some("00ff"));
        assert_eq!(app_config.axum.domainname, "tendabike.example.com");
        assert_eq!(app_config.axum.strava_client_id.as_deref(), Some("sid"));
        assert_eq!(
            app_config.axum.strava_client_secret.as_deref(),
            Some("ssec")
        );
        assert_eq!(app_config.axum.icu_client_id.as_deref(), Some("iid"));
        assert_eq!(app_config.axum.icu_client_secret.as_deref(), Some("isec"));
        assert_eq!(app_config.axum.icu_webhook_secret, "hook");
        assert_eq!(app_config.axum.log_filter.as_deref(), Some("debug"));
    }

    #[test]
    fn defaults_apply_when_keys_are_absent() {
        let app_config = from_config(&config(&[]));
        assert_eq!(app_config.database_url, "postgres://localhost/tendabike");
        assert_eq!(app_config.axum.bind_addr, "127.0.0.1:8000");
        assert_eq!(app_config.axum.static_www, "assets");
        assert_eq!(app_config.axum.domainname, "localhost:8000");
        assert_eq!(app_config.axum.icu_webhook_secret, "");
        assert_eq!(app_config.axum.log_filter, None);
        assert_eq!(app_config.axum.csrf_secret, None);
    }

    /// The nested schema end to end: a file carrying `strava:`/`icu:`
    /// sections resolves through the dotted keys, and the secrets file
    /// overrides a section's credential key by key.
    #[test]
    fn nested_provider_sections_resolve_end_to_end() {
        let dir = scratch_dir("nested_e2e");
        let path = dir.join("dev.yaml");
        fs::write(
            &path,
            "strava:\n  client_id: sid\n  client_secret: ssec\nicu:\n  client_id: iid\n  client_secret: isec\n  webhook_secret: hook\n",
        )
        .unwrap();
        fs::write(
            dir.join("dev.secrets.yaml"),
            "icu:\n  webhook_secret: real-hook\n",
        )
        .unwrap();

        let app_config = from_config(&load_file(&path).expect("the config file loads"));
        assert_eq!(app_config.axum.strava_client_id.as_deref(), Some("sid"));
        assert_eq!(app_config.axum.icu_client_id.as_deref(), Some("iid"));
        assert_eq!(
            app_config.axum.icu_webhook_secret, "real-hook",
            "the secrets file overrides the section's key"
        );
    }

    // --- subset providers (ADR-0016) --------------------------------------

    /// A missing Strava client id disables the provider — it does not
    /// panic the startup.
    #[test]
    fn missing_strava_client_id_disables_strava() {
        let app_config = from_config(&config(&[("icu.client_id", "iid")]));
        assert!(app_config.axum.strava_client_id.is_none());
        assert!(app_config.axum.strava_client_secret.is_none());
        assert_eq!(app_config.axum.icu_client_id.as_deref(), Some("iid"));
    }

    /// A missing intervals.icu client id disables the provider — it does
    /// not panic the startup.
    #[test]
    fn missing_icu_client_id_disables_icu() {
        let app_config = from_config(&config(&[("strava.client_id", "sid")]));
        assert_eq!(app_config.axum.strava_client_id.as_deref(), Some("sid"));
        assert!(app_config.axum.icu_client_id.is_none());
        assert!(app_config.axum.icu_client_secret.is_none());
    }

    /// Both client ids missing: the instance runs with no providers (the
    /// frontend shows the failure page) — the startup does not panic.
    #[test]
    fn no_client_id_disables_every_provider() {
        let app_config = from_config(&config(&[]));
        assert!(app_config.axum.strava_client_id.is_none());
        assert!(app_config.axum.icu_client_id.is_none());
    }
}
