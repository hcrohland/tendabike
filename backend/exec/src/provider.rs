//! The executor's door into the provider layer's direct ops (the
//! [`DomainFacade`](crate::DomainFacade) precedent applied to the provider
//! side): the thirteen direct ops the registry's `ProviderService` impl
//! forwards, each a one-line forward to the corresponding provider-layer
//! free function (the `dispatch` module's single `match provider`, or the
//! onboarding module's op), generic over the store.
//!
//! The trait carries no `Store<…>` bound (the `DomainFacade` precedent): the
//! seam is provider-agnostic, and the concrete bound rides on the impl —
//! [`ProviderOpsImpl`] bounds on the [`ProviderStore`] supertrait. Under
//! `cfg(test)`, `mockall`'s `#[automock]` generates [`MockProviderOps`] —
//! the executor's suite mocks the provider functions through it and never
//! names the provider crate's store types.
//!
//! [`ProviderStore`]: tb_provider::ProviderStore

use tb_provider::EntityFacade;
use tb_provider::OnboardingStatus;
use tb_provider::Provider;
use tb_provider::ProviderStore;

use crate::facade::{ActivityId, PartId, Session, Summary, TbResult, UserId};

/// The provider layer's direct ops as a seam (ADR-0014): the registry's
/// `ProviderService` impl opens each op's transaction and forwards the
/// connection through this trait — the concrete impl runs the provider
/// layer's free functions, so the registry names no provider dispatch and no
/// driver. The trait carries no `Store<…>` bound (the `DomainFacade`
/// precedent): the seam is provider-agnostic, and the concrete bound rides
/// on the impl.
#[async_trait::async_trait]
#[cfg_attr(test, mockall::automock)]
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
}

/// The concrete [`ProviderOps`]: a stateless forward to the provider layer's
/// direct-op free functions, driving the domain work through the entity-op
/// facade it carries. The store bound rides here (the `DomainFacadeImpl`
/// precedent): the trait carries no `Store<…>` bound.
pub struct ProviderOpsImpl<F> {
    facade: F,
}

impl<F> ProviderOpsImpl<F> {
    /// The ops over the given entity-op facade (the provider's door into
    /// the domain, ADR-0013).
    pub fn new(facade: F) -> Self {
        Self { facade }
    }
}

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
        tb_provider::dispatch::login(provider, code, scope, verifier, &self.facade, store).await
    }

    async fn accept_event(
        &self,
        provider: Provider,
        body: &str,
        store: &mut C,
    ) -> TbResult<Vec<UserId>> {
        tb_provider::dispatch::accept_event(provider, body, store).await
    }

    async fn sync(&self, user_id: UserId, event_time: i64, store: &mut C) -> TbResult<()> {
        tb_provider::dispatch::sync(user_id, event_time, store).await
    }

    async fn deauthorize(
        &self,
        session: &mut dyn Session,
        tbid: UserId,
        store: &mut C,
    ) -> TbResult<()> {
        tb_provider::dispatch::deauthorize(session, tbid, store).await
    }

    async fn delete_user(
        &self,
        session: &mut dyn Session,
        tbid: UserId,
        store: &mut C,
    ) -> TbResult<()> {
        tb_provider::dispatch::delete_user(session, tbid, &self.facade, store).await
    }

    async fn activity_url(
        &self,
        session: Box<dyn Session>,
        id: ActivityId,
        store: &mut C,
    ) -> TbResult<String> {
        tb_provider::dispatch::activity_url(session, id, &self.facade, store).await
    }

    async fn gear_url(
        &self,
        session: Box<dyn Session>,
        id: PartId,
        store: &mut C,
    ) -> TbResult<Option<String>> {
        tb_provider::dispatch::gear_url(session, id, &self.facade, store).await
    }

    async fn user_url(&self, id: UserId, store: &mut C) -> TbResult<String> {
        tb_provider::dispatch::user_url(id, store).await
    }

    async fn provider_of(&self, id: UserId, store: &mut C) -> TbResult<Provider> {
        tb_provider::provider_of(store, id).await
    }

    async fn onboard_gear(&self, user_id: UserId, store: &mut C) -> TbResult<Summary> {
        tb_provider::onboard_gear(user_id, &self.facade, store).await
    }

    async fn onboard_sync(&self, user_id: UserId, time: i64, store: &mut C) -> TbResult<()> {
        tb_provider::onboard_sync(user_id, time, store).await
    }

    async fn onboard_postpone(&self, user_id: UserId, store: &mut C) -> TbResult<()> {
        tb_provider::onboard_postpone(user_id, store).await
    }

    async fn onboarding_status(
        &self,
        user_id: UserId,
        store: &mut C,
    ) -> TbResult<OnboardingStatus> {
        tb_provider::onboarding_status(user_id, store).await
    }
}
