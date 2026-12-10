/*
  tendabike - the bike maintenance tracker

  Copyright (C) 2023  Christoph Rohland

  This program is free software: you can redistribute it and/or modify
  it under the terms of the GNU Affero General Public License as published
  by the Free Software Foundation, either version 3 of the License, or
  (at your option) any later version.

  This program is distributed in the hope that it will be useful,
  but WITHOUT ANY WARRANTY; without even the implied warranty of
  MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
  GNU Affero General Public License for more details.

  You should have received a copy of the GNU Affero General Public License
  along with this program.  If not, see <https://www.gnu.org/licenses/>.

*/

//! The provider-agnostic provider service (ADR-0014): the direct ops a
//! presentation layer drives the provider's user lifecycle, the rider's
//! onboarding, and redirect URLs through. The executor's `Registry` implements
//! it as a thin forward — each op opens the transaction, hands the connection
//! to the provider layer's direct ops through the [`ProviderOps`](crate::ProviderOps)
//! seam (the single `match provider` lives in the ops impl), and commits.
//!
//! The in-transaction ops. The target-keyed ops (`sync`, `deauthorize`,
//! `delete_user`, `gear_url`, `user_url`) dispatch on the target's real
//! provider, derived in-transaction (ADR-0014), not on the route. The
//! route-keyed ops (`login`, `accept_event`) take the typed [`Provider`] as a
//! parameter (the route knows it from the URL) plus opaque string input (the
//! authorization code, scope, and PKCE code verifier, the raw webhook body) —
//! no driver wire type crosses the seam. The onboarding ops (`onboard_gear`,
//! `onboard_sync`, `onboard_postpone`, `onboarding_status`, spec #1131) act
//! on the session's rider — each a provider direct op owning its transaction
//! (the provider layer's onboarding module resolves the provider and drives
//! the drivers).
//! The redirect-URL ops: `activity_url` is keyed by the provider parsed from
//! the activity id's prefix; `user_url` (total, `TbResult<String>`) and
//! `gear_url` (the one non-total op, `TbResult<Option<String>>` — icu gear
//! has no public page) are target-keyed.
//!
//! `#[async_trait]`; object-safe for `Arc<dyn ProviderService>`, which keeps
//! a presentation layer's state non-generic.
//!
//! The trait carries no `Store<…>` bound (the `DomainFacade` precedent): the
//! seam is provider-agnostic, and the concrete bound rides on the impl (the
//! executor's `Registry` impls it over the
//! [`ProviderStore`](crate::ProviderStore) supertrait).

use crate::OnboardingStatus;
use crate::Provider;
use crate::facade::{ActivityId, PartId, Session, Summary, TbResult, UserId};

/// The provider-agnostic provider service (ADR-0014): the direct ops a
/// presentation layer drives the provider through. The target-keyed ops
/// (`sync`, `deauthorize`, `delete_user`, `gear_url`, `user_url`) dispatch on
/// the target's real provider, derived in-transaction from the
/// provider-internal data; the route-keyed ops (`login`, `accept_event`) take
/// the typed [`Provider`] as a parameter, and `activity_url` is keyed by the
/// provider parsed from the activity id's prefix. The onboarding ops
/// (`onboard_gear`, `onboard_sync`, `onboard_postpone`, `onboarding_status`,
/// spec #1131) act on the session's rider. The executor's `Registry`
/// implements it as a thin forward (each op opens the transaction, forwards
/// through the provider layer's [`ProviderOps`](crate::ProviderOps) seam,
/// and commits — no provider dispatch in the executor crate).
///
/// The trait carries no `Store<…>` bound (the `DomainFacade` precedent): the
/// seam is provider-agnostic, and the concrete bound rides on the impl.
#[cfg_attr(feature = "test-support", mockall::automock)]
#[async_trait::async_trait]
pub trait ProviderService: Send + Sync {
    /// The login (ADR-0014): one transaction — the provider layer's ops do
    /// the provider's login work (the scope check, the token exchange,
    /// the athlete wire-shape parsing, and the upsert), returning the
    /// identity and the admin flag. The provider is the route's (it knows it
    /// from the URL); `code`, `scope`, and `verifier` are the opaque callback
    /// values — no driver wire type crosses the seam. `verifier` is the PKCE
    /// code verifier (intervals.icu-only — the Strava flow ignores it).
    async fn login<'a>(
        &self,
        provider: Provider,
        code: &'a str,
        scope: &'a str,
        verifier: Option<&'a str>,
    ) -> TbResult<(UserId, bool)>;

    /// The webhook intake (ADR-0014): one transaction — the provider
    /// layer's ops do the provider's intake work (the envelope parse,
    /// the secret verification, the event filtering, the timestamp parse, and
    /// the queue insert), then the registry wakes each queued user
    /// (fire-and-forget). `body` is the raw webhook body — no driver wire
    /// type crosses the seam.
    async fn accept_event(&self, provider: Provider, body: &str) -> TbResult<()>;

    /// The per-user sync (ADR-0014): enqueue a `Sync` event on the user's
    /// provider queue. One transaction — the provider layer's ops read
    /// the user's real provider in-transaction and enqueue the event (the
    /// Strava `strava_events` row, the icu onboarding cutover), then commits.
    async fn sync(
        &self,
        session: Box<dyn Session>,
        user_id: UserId,
        event_time: i64,
    ) -> TbResult<()>;

    /// The deauthorization (ADR-0014): one transaction — the provider layer's
    /// ops resolve the target's real provider in-transaction, then
    /// build their session and deauthorize (admin-only — the driver
    /// verifies the acting session is an admin).
    async fn deauthorize(&self, session: Box<dyn Session>, tbid: UserId) -> TbResult<()>;

    /// The user delete (ADR-0014): one transaction — the provider layer's
    /// ops resolve the target's real provider in-transaction, then
    /// build their session and delete (the deauthorization plus the row
    /// deletions).
    async fn delete_user(&self, session: Box<dyn Session>, tbid: UserId) -> TbResult<()>;

    /// The activity redirect URL (ADR-0014): one transaction — the provider
    /// layer's `activity_url` op for `id`, keyed by the provider parsed from
    /// the activity id's prefix (gated on the acting session's ownership),
    /// then the provider URL.
    async fn activity_url(&self, session: Box<dyn Session>, id: ActivityId) -> TbResult<String>;

    /// The gear redirect URL (ADR-0014): one transaction — the provider
    /// layer's `gear_url` op for `id` (gated on the acting session's
    /// ownership — the part read is the check). The one non-total op: icu
    /// gear has no public page, so the icu arm is the typed absence
    /// (`None`) — the route maps it to a no-op.
    async fn gear_url(&self, session: Box<dyn Session>, id: PartId) -> TbResult<Option<String>>;

    /// The user redirect URL (ADR-0014): one transaction — the provider
    /// layer's `user_url` op for the target's tbid (no session: the route has
    /// no user context to gate on). The icu arm builds the public athlete
    /// profile page.
    async fn user_url(&self, id: UserId) -> TbResult<String>;

    /// The user's provider identity (ADR-0014): one transaction — the
    /// provider layer's `provider_of` lookup, derived from the
    /// provider-internal user data (the domain stores no provider). The web
    /// layer's `GET /user` response calls it to populate the client's
    /// `user.provider` field.
    async fn user_provider(&self, id: UserId) -> TbResult<Provider>;

    /// The onboarding gear import (spec #1131): the rider's first-run gear
    /// import, one transaction the registry owns — the provider layer's
    /// onboarding op guards (pending only), resolves the provider
    /// in-transaction, runs the driver's gear import, and reports the
    /// created parts as the [`Summary`] (the frame the registry delivers —
    /// the route answers 204; the dialog's chips derive from the parts
    /// state). The session carries the rider's identity (the op acts on the
    /// session's user).
    async fn onboard_gear(&self, session: Box<dyn Session>) -> TbResult<Summary>;

    /// The onboarding activity sync (spec #1131): the rider's initial sync
    /// trigger, one provider-owned transaction — the op guards (the initial
    /// sync not yet completed), transitions the status to completed, and
    /// queues the sync through the kit's sync-enqueue op (the same kit op
    /// the admin trigger converges on); both halves commit together, so the
    /// stuck-state trap cannot arise. The session carries the rider's
    /// identity; `time` is the sync's lower bound (the kit op's
    /// future-time guard applies).
    async fn onboard_sync(&self, session: Box<dyn Session>, time: i64) -> TbResult<()>;

    /// The onboarding postponement (spec #1131): one transaction — the op
    /// shares the uniform preamble (it resolves the provider in-transaction
    /// and gates on the enabled set — the freeze declines a disabled provider
    /// with a clear error; spec #1131's amendment supersedes the earlier
    /// provider-free shape), then guards (pending only) and transitions the
    /// status to initial-sync-postponed. The session carries the rider's
    /// identity.
    async fn onboard_postpone(&self, session: Box<dyn Session>) -> TbResult<()>;

    /// The onboarding status (spec #1131): the rider's current onboarding
    /// status — the client's gating source (the dialog and the header read
    /// it from here, not from the user record). One transaction (the
    /// `user_provider` precedent): the op resolves the provider and reads
    /// the resolved driver's status row; the route extracts the rider's id
    /// from the session.
    async fn onboarding_status(&self, user_id: UserId) -> TbResult<OnboardingStatus>;

    /// The enabled providers (ADR-0016): the runtime, ordered subset of
    /// [`Provider`] (the enum's definition order) the server was
    /// configured with — the provider layer's config-derived set. No
    /// transaction: a pure config read. The web layer's `GET /api/providers`
    /// answers with it, so the client offers only the configured providers.
    fn enabled_providers(&self) -> Vec<Provider>;
}
