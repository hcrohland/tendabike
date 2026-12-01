use crate::{
    Notification, NotificationId, NotificationKind, NotificationLifecycle, NotificationSubject,
    ShopId, TbResult, UserId,
};

#[async_trait::async_trait]
/// A trait representing a store for `Notification` objects.
pub trait NotificationStore {
    /// Creates a new `Notification`.
    ///
    /// Used by domain operations as a side effect — never called directly by
    /// the user.
    #[allow(clippy::too_many_arguments)]
    async fn notification_create(
        &mut self,
        recipient: UserId,
        lifecycle: NotificationLifecycle,
        kind: NotificationKind,
        subject: NotificationSubject,
        message: Option<String>,
        shop_id: Option<ShopId>,
        shop_name: Option<String>,
        part_name: Option<String>,
    ) -> TbResult<Notification>;

    /// Reads a notification by id for the given recipient, applying its
    /// lifecycle:
    /// - **Persistent**: marks it `seen` and returns the updated row.
    /// - **Transient**: deletes the row and returns the notification as it
    ///   was before deletion.
    ///
    /// Returns `None` when no notification with that id exists for the
    /// recipient (the recipient guard: a non-recipient gets `None`, not an
    /// existence leak).
    async fn notification_read(
        &mut self,
        id: NotificationId,
        recipient: UserId,
    ) -> TbResult<Option<Notification>>;

    /// Reads all of a user's notifications, applying each one's lifecycle:
    /// - **Persistent**: marks them `seen` and returns the updated rows.
    /// - **Transient**: deletes the rows and returns the notifications as
    ///   they were before deletion.
    async fn notification_read_all(&mut self, recipient: UserId) -> TbResult<Vec<Notification>>;

    /// Gets all of a user's notifications without applying any lifecycle
    /// (pure read, for hydration).
    async fn notification_all_for_user(&mut self, recipient: UserId)
    -> TbResult<Vec<Notification>>;

    /// Deletes a notification by id for the given recipient.
    ///
    /// Returns `Some(id)` when a notification with that id existed for the
    /// recipient and was deleted, `None` when it did not (the recipient guard:
    /// a non-recipient gets `None`, not an existence leak).
    async fn notification_delete(
        &mut self,
        id: NotificationId,
        recipient: UserId,
    ) -> TbResult<Option<NotificationId>>;
}
