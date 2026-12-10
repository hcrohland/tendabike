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

//! The provider layer's direct ops as a seam (the
//! [`DomainFacade`](crate::DomainFacade) precedent applied to the provider
//! side): the fifteen direct ops the executor's registry forwards — the
//! thirteen through its `ProviderService` impl and the two batched admin ops
//! (`all_stats`, `sync_users`) through its domain-service impl — generic over
//! the store.
//!
//! The impl is the door's deep module: the dispatch bodies (the
//! `match provider` routing and the driver delegation — ADR-0014's single
//! home for the provider knowledge on the direct-op path) are private
//! methods of [`ProviderOpsImpl`], while `provider_of` and the onboarding
//! ops forward to their modules' functions. The target-keyed ops (`sync`,
//! `deauthorize`, `delete_user`, `gear_url`, `user_url`) dispatch on the
//! target's real provider, derived in-transaction (the
//! [`provider_of`](crate::provider_of) lookup, ADR-0014), not on the route:
//! a per-provider route acting on a target of the other provider follows the
//! stated identity rule instead of failing on a missing lookup.
//!
//! The store is the [`ProviderStore`](crate::ProviderStore) supertrait — the
//! single home for the "all provider stores" bound: each dispatch arm drives
//! its own driver's [`Provider`](crate::driver::Provider) interface through
//! the per-provider [`Store`](crate::store::Store) marker the supertrait
//! composes, and the switch is exhaustive over the enum. Domain work goes
//! through the entity-op facade the impl carries; the pure queue-intake ops
//! (`accept_event`, `sync`, `user_url`) need no facade.
//!
//! The trait carries no `Store<…>` bound (the `DomainFacade` precedent): the
//! seam is provider-agnostic, and the concrete bound rides on the impl —
//! [`ProviderOpsImpl`] bounds on the [`ProviderStore`] supertrait. Under the
//! `test-support` feature, `mockall`'s `#[automock]` generates
//! [`MockProviderOps`] — the executor's suite mocks the provider functions
//! through it and never names the provider crate's store types.

use crate::OnboardingStatus;
use crate::Provider;
use crate::facade::{ActivityId, PartId, Session, Summary, TbResult, UserId, UserStat};

#[cfg(all(feature = "strava", feature = "icu"))]
use crate::EntityFacade;
#[cfg(all(feature = "strava", feature = "icu"))]
use crate::ProviderActivityId;
#[cfg(all(feature = "strava", feature = "icu"))]
use crate::ProviderSpec;
#[cfg(all(feature = "strava", feature = "icu"))]
use crate::ProviderStore;
#[cfg(all(feature = "strava", feature = "icu"))]
use crate::driver::Provider as Driver;
#[cfg(all(feature = "strava", feature = "icu"))]
use crate::facade::Error;
#[cfg(all(feature = "strava", feature = "icu"))]
use crate::icu::{IcuDriver, IcuSpec};
#[cfg(all(feature = "strava", feature = "icu"))]
use crate::store::Store;
#[cfg(all(feature = "strava", feature = "icu"))]
use crate::strava::{StravaDriver, StravaSpec};
#[cfg(all(feature = "strava", feature = "icu"))]
use log::{info, warn};

/// The provider layer's direct ops as a seam (ADR-0014): the registry
/// opens each op's transaction and forwards the connection through this
/// trait — the concrete impl runs the ops itself (the dispatch bodies are
/// its private methods), so the registry names no provider dispatch and no
/// driver. The trait carries no `Store<…>` bound (the `DomainFacade`
/// precedent): the seam is provider-agnostic, and the concrete bound rides
/// on the impl.
#[async_trait::async_trait]
#[cfg_attr(feature = "test-support", mockall::automock)]
pub trait ProviderOps<C: Send + Sync>: Send + Sync {
    /// The login (ADR-0014): the provider's login work — the scope check,
    /// the token exchange, the athlete wire-shape parsing, and the upsert —
    /// returning the identity and the admin flag. `verifier` is the PKCE
    /// code verifier (intervals.icu-only — the Strava flow is a plain
    /// authorization-code exchange and ignores it).
    async fn login<'a>(
        &self,
        provider: Provider,
        code: &'a str,
        scope: &'a str,
        verifier: Option<&'a str>,
        store: &mut C,
    ) -> TbResult<(UserId, bool)>;

    /// The webhook intake (ADR-0014): the envelope parse, the secret
    /// verification, the event filtering, the timestamp parse, and the queue
    /// insert — returning the TendaBike users a row was queued for (the
    /// caller's wake list).
    async fn accept_event(
        &self,
        provider: Provider,
        body: &str,
        store: &mut C,
    ) -> TbResult<Vec<UserId>>;

    /// The per-user sync (ADR-0014): enqueue a `Sync` event on the user's
    /// provider queue (the user's real provider, read in-transaction).
    async fn sync(&self, user_id: UserId, event_time: i64, store: &mut C) -> TbResult<()>;

    /// The deauthorization (ADR-0014): revoke the target's provider token
    /// and disable their local row (admin-only — the driver verifies the
    /// acting session is an admin).
    async fn deauthorize(
        &self,
        session: &mut dyn Session,
        tbid: UserId,
        store: &mut C,
    ) -> TbResult<()>;

    /// The user delete (ADR-0014): deauthorize the target (admin-only) plus
    /// delete their provider and domain rows.
    async fn delete_user(
        &self,
        session: &mut dyn Session,
        tbid: UserId,
        store: &mut C,
    ) -> TbResult<()>;

    /// The activity redirect URL (ADR-0014): the provider's URL for `id`,
    /// keyed by the provider parsed from the activity id's prefix (gated on
    /// the acting session's ownership).
    async fn activity_url(
        &self,
        session: Box<dyn Session>,
        id: ActivityId,
        store: &mut C,
    ) -> TbResult<String>;

    /// The gear redirect URL (ADR-0014): the provider's gear page for the
    /// part `id` (gated on the acting session's ownership). The one
    /// non-total op: icu gear has no public page, so the icu arm is the
    /// typed absence (`None`).
    async fn gear_url(
        &self,
        session: Box<dyn Session>,
        id: PartId,
        store: &mut C,
    ) -> TbResult<Option<String>>;

    /// The user redirect URL (ADR-0014): the provider's public athlete
    /// profile URL for the target `tbid` (no session: the route has no user
    /// context to gate on).
    async fn user_url(&self, id: UserId, store: &mut C) -> TbResult<String>;

    /// The user's provider identity (ADR-0014): the `provider_of` lookup,
    /// derived from the provider-internal user data (the domain stores no
    /// provider).
    async fn provider_of(&self, id: UserId, store: &mut C) -> TbResult<Provider>;

    /// The onboarding gear import (spec #1131): the guards (pending only),
    /// the in-transaction provider resolve, the driver's gear import, and
    /// the created parts read back as the op's [`Summary`] (the frame the
    /// registry delivers).
    async fn onboard_gear(&self, user_id: UserId, store: &mut C) -> TbResult<Summary>;

    /// The onboarding activity sync (spec #1131): the guards (the initial
    /// sync not yet completed), the status transition to completed, and the
    /// sync queued in the caller's transaction.
    async fn onboard_sync(&self, user_id: UserId, time: i64, store: &mut C) -> TbResult<()>;

    /// The onboarding postponement (spec #974): the uniform preamble (the
    /// resolve plus the freeze gate), the guards (pending only), and the
    /// status transition to initial-sync-postponed.
    async fn onboard_postpone(&self, user_id: UserId, store: &mut C) -> TbResult<()>;

    /// The onboarding status (spec #1131): the rider's current status,
    /// through the resolved driver's table — the client's gating source.
    async fn onboarding_status(&self, user_id: UserId, store: &mut C)
    -> TbResult<OnboardingStatus>;

    /// The admin all-user stat read (spec #558 §3.3): every enabled
    /// provider's users as provider-neutral [`UserStat`]s, the two lanes
    /// driven in one transaction (the canonical global direct-op — a
    /// disabled provider's lane is skipped, ADR-0016).
    async fn all_stats(&self, store: &mut C) -> TbResult<Vec<UserStat>>;

    /// The admin trigger (spec #855): a pure activity re-sync — queue a
    /// sync for every non-disabled user on their own provider's lane
    /// (admin-only — the session must be an admin), `user_id` narrowing
    /// the trigger to one user — returning the tbids of the users a sync
    /// was queued for (the caller's per-user wake list).
    async fn sync_users(
        &self,
        session: &mut dyn Session,
        user_id: Option<UserId>,
        time: i64,
        store: &mut C,
    ) -> TbResult<Vec<UserId>>;
}

/// The concrete [`ProviderOps`]: the stateless holder of the direct-op
/// bodies — the dispatch routing (the `match provider` and the driver
/// delegation) as its private methods — driving the domain work through the
/// entity-op facade it carries. The store bound rides here (the
/// `DomainFacadeImpl` precedent): the trait carries no `Store<…>` bound.
#[cfg(all(feature = "strava", feature = "icu"))]
pub struct ProviderOpsImpl<F> {
    facade: F,
}

#[cfg(all(feature = "strava", feature = "icu"))]
impl<F> ProviderOpsImpl<F> {
    /// The ops over the given entity-op facade (the provider's door into
    /// the domain, ADR-0013).
    pub fn new(facade: F) -> Self {
        Self { facade }
    }

    // The dispatch bodies: the `match provider` routing and the driver
    // delegation. The trait impl's one-line forwards resolve here, so the
    // trait methods stay thin and the provider knowledge lives in this
    // impl.

    /// The provider-agnostic `login` dispatch (ADR-0014): the provider's
    /// login work — the scope check, the token exchange, the athlete
    /// wire-shape parsing, and the upsert — returning the identity and the
    /// admin flag. The provider is the route's (it knows it from the URL);
    /// `code`, `scope`, and `verifier` are the opaque callback values (no
    /// driver wire type crosses the seam). `verifier` is the PKCE code
    /// verifier (intervals.icu-only — the Strava flow is a plain
    /// authorization-code exchange and ignores it); the icu arm requires it
    /// (the web layer always recovers it from the signed state, so its
    /// absence is a protocol violation).
    async fn dispatch_login<S>(
        &self,
        provider: Provider,
        code: &str,
        scope: &str,
        verifier: Option<&str>,
        store: &mut S,
    ) -> TbResult<(UserId, bool)>
    where
        S: ProviderStore,
        F: EntityFacade<S>,
    {
        // A disabled provider is a graceful freeze (ADR-0016): no OAuth
        // without credentials — a clear "unavailable", not a token exchange.
        crate::config::require_enabled(provider)?;
        match provider {
            Provider::Strava => StravaDriver::login(code, scope, None, &self.facade, store).await,
            Provider::Icu => IcuDriver::login(code, scope, verifier, &self.facade, store).await,
        }
    }

    /// The provider-agnostic `accept_event` dispatch (ADR-0014): the
    /// provider's webhook intake work — the envelope parse, the secret
    /// verification, the event filtering, the timestamp parse, and the queue
    /// insert — returning the TendaBike users a row was queued for (the
    /// caller's wake list). The provider is the route's (it knows it from
    /// the URL); `body` is the raw webhook body (no driver wire type crosses
    /// the seam). A pure queue-intake op: it drives no domain work, so it
    /// takes no facade.
    async fn dispatch_accept_event<S>(
        &self,
        provider: Provider,
        body: &str,
        store: &mut S,
    ) -> TbResult<Vec<UserId>>
    where
        S: ProviderStore,
    {
        // A disabled provider's webhook is declined (ADR-0016): the clear
        // `Unavailable` error answers a non-2xx, so the sender retries and
        // the event is not lost — re-adding the credential restores the
        // provider and its syncs.
        crate::config::require_enabled(provider)?;
        match provider {
            Provider::Strava => StravaDriver::accept_event(body, store).await,
            Provider::Icu => IcuDriver::accept_event(body, store).await,
        }
    }

    /// The provider-agnostic `sync` dispatch (ADR-0014): enqueue a `Sync`
    /// event on the user's provider queue — the single form of the batched
    /// admin trigger ([`sync_users`](Self::dispatch_sync_users)): the user's real
    /// provider, read in-transaction, then the marker's driver's
    /// [`insert_sync`](Driver::insert_sync) — the kit's one sync-enqueue op.
    /// No gear import: gear import is an onboarding-only concern. A pure
    /// queue-intake op: it drives no domain work, so it takes no facade.
    async fn dispatch_sync<S>(
        &self,
        user_id: UserId,
        event_time: i64,
        store: &mut S,
    ) -> TbResult<()>
    where
        S: ProviderStore,
    {
        let provider = crate::provider_of(store, user_id).await?;
        // A disabled provider's sync fails loudly (ADR-0016): the graceful
        // freeze is a clear "provider disabled" error, not a silent no-op.
        crate::config::require_enabled(provider)?;
        match provider {
            Provider::Strava => StravaDriver::insert_sync(user_id, event_time, store).await,
            Provider::Icu => IcuDriver::insert_sync(user_id, event_time, store).await,
        }
    }

    /// The provider-agnostic `trigger_processing` dispatch (spec #855): a
    /// pure activity re-sync — queue a sync for every non-disabled user on
    /// their own provider's lane, without re-importing gear (gear import is
    /// an onboarding-only concern). A Strava user gets a Strava `Sync`
    /// event; an icu user gets the bare `SYNC` event — both through the
    /// marker's driver's [`insert_sync`](Driver::insert_sync), the kit's one
    /// sync-enqueue op. `user_id` narrows the trigger to one user,
    /// regardless of provider (a user with no row in either table is a
    /// `NotFound`). Returns the tbids of the users a sync was queued for —
    /// the caller's per-user wake list.
    async fn dispatch_sync_users<S>(
        &self,
        session: &mut dyn Session,
        user_id: Option<UserId>,
        time: i64,
        store: &mut S,
    ) -> TbResult<Vec<UserId>>
    where
        S: ProviderStore,
    {
        if !session.is_admin() {
            return Err(Error::Forbidden(
                "only an admin can trigger processing".to_string(),
            ));
        }

        // Which lanes to run: both for the all-users trigger, the one the
        // target user belongs to for a single-user trigger (the
        // `provider_of` lookup).
        let provider = match user_id {
            Some(id) => Some(crate::provider_of(store, id).await?),
            None => None,
        };

        let mut queued = Vec::new();

        // A disabled provider's lane is skipped (ADR-0016: the admin sync
        // skips its users — their syncs would fail with the clear error
        // anyway).
        if provider.is_none() || provider == Some(Provider::Strava) {
            queued.extend(sync_users_lane::<StravaSpec, _>(user_id, time, store).await?);
        }
        if provider.is_none() || provider == Some(Provider::Icu) {
            queued.extend(sync_users_lane::<IcuSpec, _>(user_id, time, store).await?);
        }

        Ok(queued)
    }

    /// The provider-agnostic `all_stats` dispatch (spec #558 §3.3): the
    /// canonical global direct-op (all users, all providers) — every enabled
    /// provider's users as provider-neutral [`UserStat`]s, each row stamped
    /// with its provider's wire value by the driver's `all_stats`. The
    /// admin's list is provider-agnostic (an admin of one provider sees the
    /// other provider's users too), so the two lanes are driven in one
    /// transaction and the results concatenated, in the `Provider` enum's
    /// definition order. A disabled provider's lane is skipped (ADR-0016:
    /// its users are frozen on this server, not listed). It is deliberately
    /// not a per-user [`ProviderLane`](crate::ProviderLane) op: the lane
    /// seam is the executor's per-user loop, and a global admin read does
    /// not fit it.
    async fn dispatch_all_stats<S>(&self, store: &mut S) -> TbResult<Vec<UserStat>>
    where
        S: ProviderStore,
        F: EntityFacade<S>,
    {
        let mut stats = Vec::new();

        // The Strava lane: a disabled provider's lane is skipped (ADR-0016).
        if crate::enabled_providers().contains(&Provider::Strava) {
            stats.extend(StravaDriver::all_stats(&self.facade, store).await?);
        }

        // The icu lane: a disabled provider's lane is skipped (ADR-0016).
        if crate::enabled_providers().contains(&Provider::Icu) {
            stats.extend(IcuDriver::all_stats(&self.facade, store).await?);
        }

        Ok(stats)
    }

    /// The provider-agnostic `deauthorize` dispatch (ADR-0014): revoke the
    /// target's provider token and disable their local row (admin-only — the
    /// driver verifies the acting session is an admin). The provider is the
    /// target's real one, derived in-transaction from the provider-internal
    /// user data.
    async fn dispatch_deauthorize<S>(
        &self,
        session: &mut dyn Session,
        tbid: UserId,
        store: &mut S,
    ) -> TbResult<()>
    where
        S: ProviderStore,
    {
        let provider = crate::provider_of(store, tbid).await?;
        match provider {
            Provider::Strava => StravaDriver::user_deauthorize(session, tbid, store).await,
            Provider::Icu => IcuDriver::user_deauthorize(session, tbid, store).await,
        }
    }

    /// The provider-agnostic `delete_user` dispatch (ADR-0014): deauthorize
    /// the target (admin-only) plus delete their provider and domain rows.
    /// The provider is the target's real one, read in-transaction.
    async fn dispatch_delete_user<S>(
        &self,
        session: &mut dyn Session,
        tbid: UserId,
        store: &mut S,
    ) -> TbResult<()>
    where
        S: ProviderStore,
        F: EntityFacade<S>,
    {
        let provider = crate::provider_of(store, tbid).await?;
        match provider {
            Provider::Strava => StravaDriver::user_delete(session, tbid, &self.facade, store).await,
            Provider::Icu => IcuDriver::user_delete(session, tbid, &self.facade, store).await,
        }
    }

    /// The provider-agnostic `activity_url` dispatch (ADR-0014): the
    /// provider's URL for `id`, gated on the acting session's ownership (the
    /// read is the ownership check). The provider is the activity id's own —
    /// parsed from its prefix (the single home for the prefix knowledge,
    /// ADR-0013), not the route.
    async fn dispatch_activity_url<S>(
        &self,
        session: Box<dyn Session>,
        id: ActivityId,
        store: &mut S,
    ) -> TbResult<String>
    where
        S: ProviderStore,
        F: EntityFacade<S>,
    {
        let provider = Provider::try_from(ProviderActivityId::try_from(id.clone())?)?;
        match provider {
            Provider::Strava => StravaDriver::activity_url(session, id, &self.facade, store).await,
            Provider::Icu => IcuDriver::activity_url(session, id, &self.facade, store).await,
        }
    }

    /// The provider-agnostic `gear_url` dispatch (ADR-0014): the provider's
    /// gear page for the part `id`, gated on the acting session's ownership.
    /// The provider is the part's real one, derived in-transaction (the
    /// [`provider_of`](crate::provider_of) lookup). The one non-total op: icu
    /// gear is a private settings item with no public page, so the icu arm is
    /// the typed absence (`None`) — the route maps it to a no-op.
    async fn dispatch_gear_url<S>(
        &self,
        session: Box<dyn Session>,
        id: PartId,
        store: &mut S,
    ) -> TbResult<Option<String>>
    where
        S: ProviderStore,
        F: EntityFacade<S>,
    {
        // The part read is the ownership check; the provider is the part
        // owner's real one (the domain stores no provider). The arms drive the
        // driver's `gear_url` from the read part: the Strava arm's source, the
        // icu arm the typed absence (icu gear has no public page).
        let part = self.facade.part(id, session, store).await?;
        let provider = crate::provider_of(store, part.owner).await?;
        match provider {
            Provider::Strava => StravaDriver::gear_url(&part),
            Provider::Icu => IcuDriver::gear_url(&part),
        }
    }

    /// The provider-agnostic `user_url` dispatch (ADR-0014): the provider's
    /// public athlete profile URL for the target `tbid` (no session: the
    /// route has no user context to gate on). The provider is the target's
    /// real one, derived in-transaction (the [`provider_of`](crate::provider_of)
    /// lookup). The icu arm builds the public athlete profile page from the
    /// icu user row's athlete id. A pure data-store read: it drives no domain
    /// work, so it takes no facade.
    async fn dispatch_user_url<S>(&self, id: UserId, store: &mut S) -> TbResult<String>
    where
        S: ProviderStore,
    {
        let provider = crate::provider_of(store, id).await?;
        match provider {
            Provider::Strava => StravaDriver::user_url(id, store).await,
            Provider::Icu => IcuDriver::user_url(id, store).await,
        }
    }
}

/// One provider's lane of the `trigger_processing` fan-out: a
/// sync per non-disabled user of this marker's provider — the enabled gate
/// ([`enabled_providers`](crate::enabled_providers), ADR-0016), the user
/// fetch (all users, or the one `user_id` names), the disabled-user skip, and
/// the enqueue through the marker's driver's
/// [`insert_sync`](Driver::insert_sync) — the kit's one sync-enqueue op.
/// Returns the tbids of the users a sync was queued for — the caller's
/// per-user wake list.
#[cfg(all(feature = "strava", feature = "icu"))]
async fn sync_users_lane<P, S>(
    user_id: Option<UserId>,
    time: i64,
    store: &mut S,
) -> TbResult<Vec<UserId>>
where
    P: ProviderSpec,
    S: Store<P>,
{
    if !crate::enabled_providers().contains(&P::PROVIDER) {
        return Ok(Vec::new());
    }
    let users = match user_id {
        Some(id) => vec![Store::<P>::user_get_by_tbid(store, id).await?],
        None => Store::<P>::user_get_all(store).await?,
    };
    let mut queued = Vec::new();
    for user in users {
        if P::Driver::disabled(&user) {
            warn!("user {} disabled, skipping", P::user_owner(&user));
            continue;
        }
        info!("Adding sync for {:?} at {time}", P::user_tbid(&user));
        P::Driver::insert_sync(*P::user_tbid(&user), time, store).await?;
        queued.push(*P::user_tbid(&user));
    }
    Ok(queued)
}

#[cfg(all(feature = "strava", feature = "icu"))]
#[async_trait::async_trait]
impl<C, F> ProviderOps<C> for ProviderOpsImpl<F>
where
    C: ProviderStore,
    F: EntityFacade<C>,
{
    async fn login<'a>(
        &self,
        provider: Provider,
        code: &'a str,
        scope: &'a str,
        verifier: Option<&'a str>,
        store: &mut C,
    ) -> TbResult<(UserId, bool)> {
        self.dispatch_login(provider, code, scope, verifier, store)
            .await
    }

    async fn accept_event(
        &self,
        provider: Provider,
        body: &str,
        store: &mut C,
    ) -> TbResult<Vec<UserId>> {
        self.dispatch_accept_event(provider, body, store).await
    }

    async fn sync(&self, user_id: UserId, event_time: i64, store: &mut C) -> TbResult<()> {
        self.dispatch_sync(user_id, event_time, store).await
    }

    async fn deauthorize(
        &self,
        session: &mut dyn Session,
        tbid: UserId,
        store: &mut C,
    ) -> TbResult<()> {
        self.dispatch_deauthorize(session, tbid, store).await
    }

    async fn delete_user(
        &self,
        session: &mut dyn Session,
        tbid: UserId,
        store: &mut C,
    ) -> TbResult<()> {
        self.dispatch_delete_user(session, tbid, store).await
    }

    async fn activity_url(
        &self,
        session: Box<dyn Session>,
        id: ActivityId,
        store: &mut C,
    ) -> TbResult<String> {
        self.dispatch_activity_url(session, id, store).await
    }

    async fn gear_url(
        &self,
        session: Box<dyn Session>,
        id: PartId,
        store: &mut C,
    ) -> TbResult<Option<String>> {
        self.dispatch_gear_url(session, id, store).await
    }

    async fn user_url(&self, id: UserId, store: &mut C) -> TbResult<String> {
        self.dispatch_user_url(id, store).await
    }

    async fn provider_of(&self, id: UserId, store: &mut C) -> TbResult<Provider> {
        crate::provider_of(store, id).await
    }

    async fn onboard_gear(&self, user_id: UserId, store: &mut C) -> TbResult<Summary> {
        crate::onboard_gear(user_id, &self.facade, store).await
    }

    async fn onboard_sync(&self, user_id: UserId, time: i64, store: &mut C) -> TbResult<()> {
        crate::onboard_sync(user_id, time, store).await
    }

    async fn onboard_postpone(&self, user_id: UserId, store: &mut C) -> TbResult<()> {
        crate::onboard_postpone(user_id, store).await
    }

    async fn onboarding_status(
        &self,
        user_id: UserId,
        store: &mut C,
    ) -> TbResult<OnboardingStatus> {
        crate::onboarding_status(user_id, store).await
    }

    async fn all_stats(&self, store: &mut C) -> TbResult<Vec<UserStat>> {
        self.dispatch_all_stats(store).await
    }

    async fn sync_users(
        &self,
        session: &mut dyn Session,
        user_id: Option<UserId>,
        time: i64,
        store: &mut C,
    ) -> TbResult<Vec<UserId>> {
        self.dispatch_sync_users(session, user_id, time, store)
            .await
    }
}

#[cfg(all(test, feature = "strava", feature = "icu"))]
pub(crate) mod providerops_tests;
