//! The onboarding machinery (spec #1131, ADR-0022): the provider-owned
//! first-run lifecycle — the status state ([`OnboardingStatus`]), its
//! guards, and the three transitions the onboarding routes drive (the gear
//! import, the sync queueing, the postponement).
//!
//! The state lives here because the lifecycle does: the status type, its
//! guards, and its transitions are edited together, and the domain's `User`
//! carries no onboarding field. The status column lives on the driver's user
//! row (`strava_users.onboarding_status` / `icu_users.onboarding_status` —
//! physical placement follows logical ownership), read and written through
//! the per-driver [`Store`](crate::store::Store) markers' status methods.
//!
//! The three ops are provider direct ops (the registry forwards them, owning
//! each transaction, like the [`ProviderOps`](crate::ProviderOps) ops): each shares
//! one uniform preamble — resolve the user's provider in-transaction (the
//! [`provider_of`] lookup plus the enabled-provider gate — the freeze declines
//! a disabled provider with a clear error) — then the status guard, then the
//! transition — and is composed from the driver primitives that already exist
//! — the same primitives the admin onboard drives; the user path and the
//! admin path converge on the same kit op for the sync step
//! ([`insert_sync`](crate::queue::insert_sync)).

use crate::facade::{Error, TbResult};

/// The user's onboarding status: the provider-owned first-run lifecycle
/// state (spec #1131). The wire encoding is the driver user rows'
/// `onboarding_status` column's integer encoding — the two agree. The serde
/// derives are feature-gated like the crate's other serde users (the type
/// itself is not: the [`ProviderService`](crate::ProviderService) status read
/// names it in every configuration).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[cfg_attr(
    any(feature = "strava", feature = "icu"),
    derive(serde::Serialize, serde::Deserialize)
)]
#[cfg_attr(
    any(feature = "strava", feature = "icu"),
    serde(rename_all = "snake_case")
)]
#[repr(i32)]
pub enum OnboardingStatus {
    /// User has not completed initial activity sync.
    #[default]
    Pending = 0,
    /// User chose to postpone initial activity sync.
    InitialSyncPostponed = 2,
    /// User has completed onboarding.
    Completed = 99,
}

impl std::convert::TryFrom<i32> for OnboardingStatus {
    type Error = Error;

    fn try_from(value: i32) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::Pending),
            2 => Ok(Self::InitialSyncPostponed),
            99 => Ok(Self::Completed),
            _ => Err(Error::BadRequest(format!(
                "Invalid onboarding status: {}",
                value
            ))),
        }
    }
}

impl From<OnboardingStatus> for i32 {
    fn from(status: OnboardingStatus) -> i32 {
        status as i32
    }
}

impl OnboardingStatus {
    /// Whether the initial sync is done (the sync op's guard reads this):
    /// only [`Completed`](Self::Completed) — a postponed rider may still
    /// trigger the sync (the header's Import Historic Activities).
    fn is_initial_sync_completed(&self) -> bool {
        matches!(self, Self::Completed)
    }

    /// The gear import's guard: only a pending rider imports gear (the
    /// import-once invariant — a completed or postponed rider's dialog is
    /// gone, and a second import would re-run the provider HTTP for gear
    /// already in state).
    fn guard_gear_import(&self) -> TbResult<()> {
        if *self != Self::Pending {
            return Err(Error::BadRequest(
                "Onboarding already completed or postponed".to_string(),
            ));
        }
        Ok(())
    }

    /// The sync queueing's guard: the initial sync is queued at most once
    /// (a completed rider's sync is already queued or drained; the kit op's
    /// read-time dedup is the concurrency backstop, the guard the user-facing
    /// one).
    fn guard_sync(&self) -> TbResult<()> {
        if self.is_initial_sync_completed() {
            return Err(Error::BadRequest(
                "Initial sync already triggered".to_string(),
            ));
        }
        Ok(())
    }

    /// The postponement's guard: only a pending rider postpones (the
    /// transition is once-per-lifetime).
    fn guard_postpone(&self) -> TbResult<()> {
        if *self != Self::Pending {
            return Err(Error::BadRequest(
                "Initial sync already completed or postponed".to_string(),
            ));
        }
        Ok(())
    }
}

/// The three onboarding transitions (spec #1131): the ops the registry's
/// `ProviderService` forwards own their transactions. Gated like the
/// [`ProviderOpsImpl`](crate::ProviderOpsImpl) body — they resolve the
/// user's provider (the [`provider_of`] lookup) and drive both drivers.
#[cfg(all(feature = "strava", feature = "icu"))]
mod ops {
    // The driver trait (`import_gear`, `insert_sync` are its methods) —
    // imported unnamed: the `Provider` *enum* (the match subject below)
    // carries the same name.
    use crate::EntityFacade;
    use crate::Provider;
    use crate::ProviderStore;
    use crate::driver::Provider as _;
    use crate::facade::{PartId, Summary, TbResult, UserId};
    use crate::icu::IcuDriver;
    use crate::onboarding::OnboardingStatus;
    use crate::session::OnBehalf;
    use crate::strava::StravaDriver;

    /// The uniform preamble the three ops share (spec #1131's amendment):
    /// resolve the user's provider in-transaction (the [`provider_of`] lookup
    /// — a user with no driver row is a `NotFound`, like every other op's),
    /// gate on the enabled set (the freeze declines a disabled provider with
    /// the clear error — ADR-0016), and read the current status from the
    /// resolved driver's table. Every user has a driver row by construction
    /// (both login upserts create the user and the driver row in one
    /// transaction), so the resolve has no provider-less special case.
    async fn preamble<S>(user_id: UserId, store: &mut S) -> TbResult<(Provider, OnboardingStatus)>
    where
        S: ProviderStore,
    {
        let provider = crate::provider_of(store, user_id).await?;
        crate::config::require_enabled(provider)?;
        let status = read_status(provider, user_id, store).await?;
        Ok((provider, status))
    }

    /// The status read through the resolved driver's table: the column lives
    /// on the driver's user row (physical placement follows logical
    /// ownership), keyed by the TendaBike user id.
    async fn read_status<S>(
        provider: Provider,
        user_id: UserId,
        store: &mut S,
    ) -> TbResult<OnboardingStatus>
    where
        S: ProviderStore,
    {
        match provider {
            Provider::Strava => {
                crate::store::Store::<crate::strava::StravaSpec>::user_get_onboarding_status(
                    store, user_id,
                )
                .await
            }
            Provider::Icu => {
                crate::store::Store::<crate::icu::IcuSpec>::user_get_onboarding_status(
                    store, user_id,
                )
                .await
            }
        }
    }

    /// The status write through the resolved driver's table (the symmetric
    /// half of [`read_status`]).
    async fn write_status<S>(
        provider: Provider,
        user_id: UserId,
        status: OnboardingStatus,
        store: &mut S,
    ) -> TbResult<()>
    where
        S: ProviderStore,
    {
        match provider {
            Provider::Strava => {
                crate::store::Store::<crate::strava::StravaSpec>::user_set_onboarding_status(
                    store, user_id, status,
                )
                .await
            }
            Provider::Icu => {
                crate::store::Store::<crate::icu::IcuSpec>::user_set_onboarding_status(
                    store, user_id, status,
                )
                .await
            }
        }
    }

    /// The onboarding gear import (the first step, spec #829): the uniform
    /// preamble (the provider resolves, the freeze gates, the status reads) →
    /// the guard (pending only) → the provider's gear import over the provider
    /// HTTP → the created parts read back and reported as the op's
    /// [`Summary`] (the frame the registry pushes through the delivery
    /// machinery — the dialog's chips derive from the parts state, not from a
    /// response body).
    ///
    /// The op owns one dedicated transaction that wraps the provider HTTP
    /// (the admin per-user sync precedent): a slow provider holds this
    /// transaction, not the user's write path. The status does not change —
    /// the rider decides on the sync next (the second step,
    /// [`onboard_sync`]), or postpones.
    pub async fn onboard_gear<S, D: EntityFacade<S>>(
        user_id: UserId,
        facade: &D,
        store: &mut S,
    ) -> TbResult<Summary>
    where
        S: ProviderStore,
    {
        // The uniform preamble, then the guard: only a pending rider imports
        // gear.
        let (provider, status) = preamble(user_id, store).await?;
        status.guard_gear_import()?;
        // The driver's gear-import primitive (the admin onboard's first
        // half): the provider HTTP, the source-keyed part
        // upsert (an existing part is reused — a double invocation
        // converges), the created part ids.
        let gear_ids: Vec<PartId> = match provider {
            Provider::Strava => StravaDriver::import_gear(user_id, facade, store).await?,
            Provider::Icu => IcuDriver::import_gear(user_id, facade, store).await?,
        };
        // The created parts ride the op's Summary (the frame's upsert
        // entries): read each back through the facade (the identity-only
        // session — the parts are the user's own gear by construction, the
        // same session the import itself creates them under).
        let mut summary = Summary::default();
        for id in gear_ids {
            let part = facade
                .part(id, Box::new(OnBehalf::new(user_id)), store)
                .await?;
            summary.parts.upsert(part);
        }
        Ok(summary)
    }

    /// The onboarding activity sync (the second step, spec #829): the uniform
    /// preamble → the guard (the initial sync not yet completed) → the status
    /// transition to completed → the sync queued through the queue kit's
    /// single sync-enqueue op (the owner lookup, the future-time guard, and
    /// the marker's sync shape composed with the event creation — the op
    /// #1128 unified, the same kit op the admin trigger converges on).
    ///
    /// One provider-owned transaction: both halves are database work, so
    /// the atomicity is free and the stuck-state trap (completed but never
    /// queued) cannot arise — a failed queueing rolls the transition back
    /// with it.
    pub async fn onboard_sync<S>(user_id: UserId, time: i64, store: &mut S) -> TbResult<()>
    where
        S: ProviderStore,
    {
        // The uniform preamble, then the guard: the initial sync is queued
        // at most once.
        let (provider, status) = preamble(user_id, store).await?;
        status.guard_sync()?;
        // The transition and the queueing commit together (the caller's
        // transaction): no stuck state.
        write_status(provider, user_id, OnboardingStatus::Completed, store).await?;
        match provider {
            Provider::Strava => StravaDriver::insert_sync(user_id, time, store).await,
            Provider::Icu => IcuDriver::insert_sync(user_id, time, store).await,
        }
    }

    /// The onboarding postponement (spec #974): the uniform preamble (the
    /// provider resolves and the freeze gates — spec #1131's amendment
    /// supersedes the earlier provider-free shape, so a disabled provider's
    /// rider is declined like every other op's) → the guard (pending only) →
    /// the status transition to initial-sync-postponed. The import is
    /// postponed, not cancelled: the provider-agnostic entry points (the
    /// header's Import Historic Activities, the user menu) serve the sync
    /// later.
    pub async fn onboard_postpone<S>(user_id: UserId, store: &mut S) -> TbResult<()>
    where
        S: ProviderStore,
    {
        // The uniform preamble, then the guard: only a pending rider
        // postpones.
        let (provider, status) = preamble(user_id, store).await?;
        status.guard_postpone()?;
        write_status(
            provider,
            user_id,
            OnboardingStatus::InitialSyncPostponed,
            store,
        )
        .await?;
        Ok(())
    }

    /// The onboarding status read (the client's gating source, spec #1131):
    /// the user's current status, through the resolved driver's table. The
    /// resolve, like every op's — a user with no driver row is a `NotFound`,
    /// though every user has one by construction — but no gate (the read is
    /// observational, the [`user_provider`](crate::provider_of) precedent: a
    /// disabled provider's rider still has a status to read, and the client's
    /// gating needs it to explain the freeze), no guard, no transition. The
    /// registry's status-endpoint forward drives it in its own transaction.
    pub async fn onboarding_status<S>(user_id: UserId, store: &mut S) -> TbResult<OnboardingStatus>
    where
        S: ProviderStore,
    {
        let provider = crate::provider_of(store, user_id).await?;
        read_status(provider, user_id, store).await
    }
}

#[cfg(all(feature = "strava", feature = "icu"))]
pub use ops::*;

#[cfg(test)]
mod tests {
    use super::OnboardingStatus;
    use crate::facade::Error;

    /// The column's integer encoding round-trips (the encoding is unchanged
    /// by the move — spec #1131): every status survives the i32 conversion,
    /// and an unknown encoding is a bad request (the same contract the
    /// domain's status type carried).
    #[test]
    fn onboarding_status_roundtrips_through_i32() {
        for status in [
            OnboardingStatus::Pending,
            OnboardingStatus::InitialSyncPostponed,
            OnboardingStatus::Completed,
        ] {
            assert_eq!(
                OnboardingStatus::try_from(i32::from(status)).unwrap(),
                status
            );
        }
        assert!(matches!(
            OnboardingStatus::try_from(1),
            Err(Error::BadRequest(msg)) if msg == "Invalid onboarding status: 1"
        ));
    }
}
