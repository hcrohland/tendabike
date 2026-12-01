//! The provider's door into the domain (spec #781).
//!
//! [`EntityFacade`] is the trait a provider goes through to reach the domain:
//! the operations a provider drives, each a one-line forward to the concrete
//! domain op, generic over the store. A provider function is generic over
//! `D: EntityFacade` (static dispatch); tests swap in the
//! [`MockEntityFacade`] (under `test-support`).
//!
//! [`MockEntityFacade`]: crate::test_support::MockEntityFacade

#![allow(clippy::too_many_arguments)]
use time::OffsetDateTime;

/// The domain types the crate's other modules need, re-exported so that
/// `provider::facade` is the sole importer of `tb_domain` (ADR-0015): every
/// other `tb_provider` module imports these from `crate::facade`, never from
/// `tb_domain` directly. The trait, its impl, and the mock below keep their
/// own `tb_domain` imports — this module is the edge's single door.
pub(crate) use tb_domain::{
    ActTypeId, Activity, ActivityId, Error, Notification, NotificationKind, NotificationLifecycle,
    NotificationSubject, Part, PartId, PartTypeId, Session, ShopId, Stat, Store, Summary, TbResult,
    UserId, UserStat,
};

/// The domain types the crate's test modules need — `test_support` and
/// `#[cfg(test)]` alike (the gate covers both) — re-exported per ADR-0015.
#[cfg(any(test, feature = "test-support"))]
pub(crate) use tb_domain::{
    MockSession, OnboardingStatus, UsageId, User,
    test_support::{mock_session, mock_session_admin},
};

/// The domain type the crate's in-crate `*_tests` modules need (the
/// `cfg(test)`-only gate: no `test-support` consumer names it).
#[cfg(test)]
pub(crate) use tb_domain::NotificationState;

/// The provider's door into the domain (spec #781): the operations a provider
/// drives, each a one-line forward to the concrete domain op, generic over the
/// store.
///
/// Dispatch is static — a provider function is generic over
/// `D: EntityFacade`. Under `test-support`, `mockall`'s `#[automock]`
/// generates [`MockEntityFacade`]; tests set expectations with the store type
/// as a turbofish, e.g. `expect_upsert_activity::<MyStore>()`.
///
/// [`MockEntityFacade`]: crate::test_support::MockEntityFacade
#[cfg_attr(any(test, feature = "test-support"), mockall::automock)]
#[async_trait::async_trait]
pub trait EntityFacade<C: Send + Sync>: Send + Sync {
    // ── Activity ─────────────────────────────────────────────────────────
    /// Upsert the activity and register its usage (the domain's
    /// `Activity::upsert`).
    async fn upsert_activity(
        &self,
        activity: Activity,
        user: Box<dyn Session>,
        store: &mut C,
    ) -> TbResult<Summary>;

    /// Read the activity (the domain's `ActivityId::read` — the ownership
    /// check is the read).
    async fn read_activity(
        &self,
        id: &ActivityId,
        user: Box<dyn Session>,
        store: &mut C,
    ) -> TbResult<Activity>;

    /// Delete the activity and unregister its usage (the domain's
    /// `ActivityId::delete`).
    async fn delete_activity(
        &self,
        id: ActivityId,
        user: Box<dyn Session>,
        store: &mut C,
    ) -> TbResult<Summary>;

    // ── Part ─────────────────────────────────────────────────────────────
    /// Create a part (the domain's `Part::create`).
    async fn create_part(
        &self,
        name: String,
        vendor: String,
        model: String,
        what: PartTypeId,
        source: Option<String>,
        purchase: OffsetDateTime,
        user: Box<dyn Session>,
        store: &mut C,
    ) -> TbResult<Part>;

    /// Look up the part carrying the given source (the domain's
    /// `Part::by_source`).
    async fn part_by_source(&self, source: &str, store: &mut C) -> TbResult<Option<Part>>;

    /// Read the part (the domain's `PartId::part` — the ownership check is
    /// the read).
    async fn part(&self, id: PartId, user: Box<dyn Session>, store: &mut C) -> TbResult<Part>;

    // ── User ─────────────────────────────────────────────────────────────
    /// Create a user (the domain's `UserId::create`). The provider is implicit
    /// in which driver's login ran — the domain stores no provider (ADR-0014).
    async fn create_user(
        &self,
        firstname: &str,
        lastname: &str,
        avatar: &Option<String>,
        store: &mut C,
    ) -> TbResult<UserId>;

    /// Update a user (the domain's `UserId::update`).
    async fn update_user(
        &self,
        id: &UserId,
        firstname: &str,
        lastname: &str,
        avatar: &Option<String>,
        store: &mut C,
    ) -> TbResult<UserId>;

    /// Read the user's stat (the domain's `UserId::get_stat`).
    async fn get_stat(&self, id: &UserId, store: &mut C) -> TbResult<Stat>;

    /// Read the user's admin flag (the domain's `UserId::is_admin`).
    async fn user_admin(&self, id: &UserId, store: &mut C) -> TbResult<bool>;

    /// Delete the user plus everything they own (the domain's
    /// `UserId::delete`).
    async fn delete_user(&self, id: &UserId, store: &mut C) -> TbResult<()>;

    // ── Notification ─────────────────────────────────────────────────────
    /// Create a notification (the domain's `Notification::create`): the
    /// store assigns the id and timestamps it. The provider's only door to
    /// mint a notification (e.g. the icu stub-skip notice, spec #764).
    async fn create_notification(
        &self,
        recipient: UserId,
        lifecycle: NotificationLifecycle,
        kind: NotificationKind,
        subject: NotificationSubject,
        message: Option<String>,
        store: &mut C,
    ) -> TbResult<Notification>;
}

/// The concrete [`EntityFacade`]: a stateless unit struct that forwards each
/// operation to the corresponding domain op.
#[derive(Debug, Default, Clone, Copy)]
pub struct EntityFacadeImpl;

#[async_trait::async_trait]
impl<C: Store + Sync + 'static> EntityFacade<C> for EntityFacadeImpl {
    async fn upsert_activity(
        &self,
        activity: Activity,
        user: Box<dyn Session>,
        store: &mut C,
    ) -> TbResult<Summary> {
        activity.upsert(&*user, store).await
    }

    async fn read_activity(
        &self,
        id: &ActivityId,
        user: Box<dyn Session>,
        store: &mut C,
    ) -> TbResult<Activity> {
        id.read(&*user, store).await
    }

    async fn delete_activity(
        &self,
        id: ActivityId,
        user: Box<dyn Session>,
        store: &mut C,
    ) -> TbResult<Summary> {
        id.delete(&*user, store).await
    }

    async fn create_part(
        &self,
        name: String,
        vendor: String,
        model: String,
        what: PartTypeId,
        source: Option<String>,
        purchase: OffsetDateTime,
        user: Box<dyn Session>,
        store: &mut C,
    ) -> TbResult<Part> {
        Part::create(name, vendor, model, what, source, purchase, &*user, store).await
    }

    async fn part_by_source(&self, source: &str, store: &mut C) -> TbResult<Option<Part>> {
        Part::by_source(source, store).await
    }

    async fn part(&self, id: PartId, user: Box<dyn Session>, store: &mut C) -> TbResult<Part> {
        id.part(&*user, store).await
    }

    async fn create_user(
        &self,
        firstname: &str,
        lastname: &str,
        avatar: &Option<String>,
        store: &mut C,
    ) -> TbResult<UserId> {
        UserId::create(firstname, lastname, avatar, store).await
    }

    async fn update_user(
        &self,
        id: &UserId,
        firstname: &str,
        lastname: &str,
        avatar: &Option<String>,
        store: &mut C,
    ) -> TbResult<UserId> {
        id.update(firstname, lastname, avatar, store).await
    }

    async fn get_stat(&self, id: &UserId, store: &mut C) -> TbResult<Stat> {
        id.get_stat(store).await
    }

    async fn user_admin(&self, id: &UserId, store: &mut C) -> TbResult<bool> {
        id.is_admin(store).await
    }

    async fn delete_user(&self, id: &UserId, store: &mut C) -> TbResult<()> {
        id.delete(store).await
    }

    async fn create_notification(
        &self,
        recipient: UserId,
        lifecycle: NotificationLifecycle,
        kind: NotificationKind,
        subject: NotificationSubject,
        message: Option<String>,
        store: &mut C,
    ) -> TbResult<Notification> {
        // The provider only mints the id-less stub-skip notice (spec #764),
        // which is not shop-scoped: no shop/part names ride it.
        Notification::create(
            recipient, lifecycle, kind, subject, message, None, None, None, store,
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The witness test's store type: a unit struct, not the domain store —
    /// the mock serves the canned outcome without touching any store, so the
    /// store type only carries the `EntityFacade<C>` parameter.
    struct LocalStore;

    /// The `#[automock]` witness is the seam a provider test mocks: set an
    /// expectation and the canned outcome is served without touching the
    /// domain. The store type `C` is inferred from the argument.
    #[tokio::test]
    async fn mock_domain_facade_serves_canned_outcome() -> TbResult<()> {
        let mut mock = MockEntityFacade::new();
        mock.expect_part_by_source()
            .returning(|_source, _store| Ok(None));
        let mut store = LocalStore;
        let part = mock.part_by_source("b1", &mut store).await?;
        assert!(part.is_none());
        Ok(())
    }
}
