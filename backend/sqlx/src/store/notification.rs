use sqlx::FromRow;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{SqlxConn, into_domain, vec_into};
use tb_domain::{
    Notification, NotificationId, NotificationKind, NotificationLifecycle, NotificationState,
    NotificationStore, PartId, ShopId, SubscriptionId, TbResult, UserId,
};

/// The database's representation of a notification.
#[derive(Clone, Debug, PartialEq, FromRow)]
struct DbNotification {
    id: Uuid,
    recipient: i32,
    lifecycle: String,
    kind: String,
    subscription_id: Option<i32>,
    part_id: Option<i32>,
    message: Option<String>,
    shop_id: Option<i32>,
    shop_name: Option<String>,
    part_name: Option<String>,
    state: String,
    created_at: OffsetDateTime,
}

/// Maps a DB row to a domain `Notification`, reconstructing the `kind`
/// variant from the row's `kind` name plus its id/name columns.
impl From<DbNotification> for Notification {
    fn from(db: DbNotification) -> Self {
        Self {
            id: db.id.into(),
            recipient: db.recipient.into(),
            lifecycle: db.lifecycle.parse().expect("valid lifecycle"),
            kind: kind_from_row(&db),
            message: db.message,
            state: db.state.parse().expect("valid state"),
            created_at: db.created_at,
        }
    }
}

/// Serializes a lifecycle to its DB string.
fn lifecycle_to_str(l: NotificationLifecycle) -> &'static str {
    match l {
        NotificationLifecycle::Transient => "transient",
        NotificationLifecycle::Persistent => "persistent",
    }
}

/// Reconstructs a `NotificationKind` from a DB row: the `kind` column names
/// the variant, the id/name columns fill in its data.
fn kind_from_row(db: &DbNotification) -> NotificationKind {
    match db.kind.as_str() {
        "sub_request" => NotificationKind::SubRequest {
            subscription_id: db
                .subscription_id
                .map(SubscriptionId::from)
                .expect("sub_request kind requires subscription_id"),
            shop_id: ShopId::from(db.shop_id.expect("sub_request kind requires shop_id")),
            shop_name: db
                .shop_name
                .clone()
                .expect("sub_request kind requires shop_name"),
        },
        "sub_response" => NotificationKind::SubResponse {
            subscription_id: db
                .subscription_id
                .map(SubscriptionId::from)
                .expect("sub_response kind requires subscription_id"),
            shop_id: ShopId::from(db.shop_id.expect("sub_response kind requires shop_id")),
            shop_name: db
                .shop_name
                .clone()
                .expect("sub_response kind requires shop_name"),
        },
        "sub_cancelled" => NotificationKind::SubCancelled {
            subscription_id: db
                .subscription_id
                .map(SubscriptionId::from)
                .expect("sub_cancelled kind requires subscription_id"),
            shop_id: ShopId::from(db.shop_id.expect("sub_cancelled kind requires shop_id")),
            shop_name: db
                .shop_name
                .clone()
                .expect("sub_cancelled kind requires shop_name"),
        },
        "part_registered" => NotificationKind::PartRegistered {
            part_id: db
                .part_id
                .map(PartId::from)
                .expect("part_registered kind requires part_id"),
            shop_id: ShopId::from(db.shop_id.expect("part_registered kind requires shop_id")),
            shop_name: db
                .shop_name
                .clone()
                .expect("part_registered kind requires shop_name"),
            part_name: db
                .part_name
                .clone()
                .expect("part_registered kind requires part_name"),
        },
        "part_unregistered" => NotificationKind::PartUnregistered {
            part_id: db
                .part_id
                .map(PartId::from)
                .expect("part_unregistered kind requires part_id"),
            shop_id: ShopId::from(db.shop_id.expect("part_unregistered kind requires shop_id")),
            shop_name: db
                .shop_name
                .clone()
                .expect("part_unregistered kind requires shop_name"),
            part_name: db
                .part_name
                .clone()
                .expect("part_unregistered kind requires part_name"),
        },
        "stubs_skipped" => NotificationKind::StubsSkipped,
        other => panic!("unknown notification kind: {other}"),
    }
}

/// The nullable id/name columns a `NotificationKind` writes to (and reads
/// back from) the row.
#[derive(Debug, Clone, PartialEq, Eq)]
struct KindCols {
    subscription_id: Option<i32>,
    part_id: Option<i32>,
    shop_id: Option<i32>,
    shop_name: Option<String>,
    part_name: Option<String>,
}

/// Extracts a `NotificationKind`'s data into its nullable DB columns.
fn kind_to_cols(kind: &NotificationKind) -> KindCols {
    match kind {
        NotificationKind::SubRequest {
            subscription_id,
            shop_id,
            shop_name,
        } => KindCols {
            subscription_id: Some(i32::from(*subscription_id)),
            part_id: None,
            shop_id: Some(i32::from(*shop_id)),
            shop_name: Some(shop_name.clone()),
            part_name: None,
        },
        NotificationKind::SubResponse {
            subscription_id,
            shop_id,
            shop_name,
        } => KindCols {
            subscription_id: Some(i32::from(*subscription_id)),
            part_id: None,
            shop_id: Some(i32::from(*shop_id)),
            shop_name: Some(shop_name.clone()),
            part_name: None,
        },
        NotificationKind::SubCancelled {
            subscription_id,
            shop_id,
            shop_name,
        } => KindCols {
            subscription_id: Some(i32::from(*subscription_id)),
            part_id: None,
            shop_id: Some(i32::from(*shop_id)),
            shop_name: Some(shop_name.clone()),
            part_name: None,
        },
        NotificationKind::PartRegistered {
            part_id,
            shop_id,
            shop_name,
            part_name,
        }
        | NotificationKind::PartUnregistered {
            part_id,
            shop_id,
            shop_name,
            part_name,
        } => KindCols {
            subscription_id: None,
            part_id: Some(i32::from(*part_id)),
            shop_id: Some(i32::from(*shop_id)),
            shop_name: Some(shop_name.clone()),
            part_name: Some(part_name.clone()),
        },
        NotificationKind::StubsSkipped => KindCols {
            subscription_id: None,
            part_id: None,
            shop_id: None,
            shop_name: None,
            part_name: None,
        },
    }
}

#[async_trait::async_trait]
impl<'c> NotificationStore for SqlxConn<'c> {
    async fn notification_create(
        &mut self,
        recipient: UserId,
        lifecycle: NotificationLifecycle,
        kind: NotificationKind,
        message: Option<String>,
    ) -> TbResult<Notification> {
        let id = Uuid::now_v7();
        let cols = kind_to_cols(&kind);
        sqlx::query_as!(
            DbNotification,
            "INSERT INTO notifications (id, recipient, lifecycle, kind, subscription_id, part_id, message, shop_id, shop_name, part_name, state, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, 'new', now())
             RETURNING *",
            id,
            i32::from(recipient),
            lifecycle_to_str(lifecycle),
            kind.name(),
            cols.subscription_id,
            cols.part_id,
            message,
            cols.shop_id,
            cols.shop_name,
            cols.part_name
        )
        .fetch_one(&mut **self.inner())
        .await
        .map_err(into_domain)
        .map(Into::into)
    }

    async fn notification_read(
        &mut self,
        id: NotificationId,
        recipient: UserId,
    ) -> TbResult<Option<Notification>> {
        // Read the notification first to determine its lifecycle. The
        // recipient guard: filter by recipient so a non-recipient gets None
        // (no existence leak).
        let id_uuid: Uuid = id.into();
        let rows: Vec<DbNotification> = sqlx::query_as!(
            DbNotification,
            "SELECT * FROM notifications WHERE id = $1 AND recipient = $2",
            id_uuid,
            i32::from(recipient)
        )
        .fetch_all(&mut **self.inner())
        .await
        .map_err(into_domain)?;

        let notif = match rows.into_iter().next() {
            Some(n) => n,
            None => return Ok(None),
        };

        let domain: Notification = notif.clone().into();

        // Apply the lifecycle: persistent → mark seen, transient → delete.
        match domain.lifecycle {
            NotificationLifecycle::Persistent => {
                sqlx::query!(
                    "UPDATE notifications SET state = 'seen' WHERE id = $1",
                    id_uuid
                )
                .execute(&mut **self.inner())
                .await
                .map_err(into_domain)?;
                // Return the updated notification (state = seen).
                let mut updated = domain;
                updated.state = NotificationState::Seen;
                Ok(Some(updated))
            }
            NotificationLifecycle::Transient => {
                sqlx::query!("DELETE FROM notifications WHERE id = $1", id_uuid)
                    .execute(&mut **self.inner())
                    .await
                    .map_err(into_domain)?;
                Ok(Some(domain))
            }
        }
    }

    async fn notification_read_all(&mut self, recipient: UserId) -> TbResult<Vec<Notification>> {
        // Mark all persistent notifications as seen and fetch them.
        let persistent: Vec<DbNotification> = sqlx::query_as!(
            DbNotification,
            "UPDATE notifications SET state = 'seen'
             WHERE recipient = $1 AND lifecycle = 'persistent' AND state = 'new'
             RETURNING *",
            i32::from(recipient)
        )
        .fetch_all(&mut **self.inner())
        .await
        .map_err(into_domain)?;

        // Delete all transient notifications and fetch them.
        let transient: Vec<DbNotification> = sqlx::query_as!(
            DbNotification,
            "DELETE FROM notifications
             WHERE recipient = $1 AND lifecycle = 'transient'
             RETURNING *",
            i32::from(recipient)
        )
        .fetch_all(&mut **self.inner())
        .await
        .map_err(into_domain)?;

        let mut result: Vec<Notification> = persistent.into_iter().map(Into::into).collect();
        result.extend(transient.into_iter().map(Into::into));
        Ok(result)
    }

    async fn notification_all_for_user(
        &mut self,
        recipient: UserId,
    ) -> TbResult<Vec<Notification>> {
        let rows: Vec<DbNotification> = sqlx::query_as!(
            DbNotification,
            "SELECT * FROM notifications WHERE recipient = $1 ORDER BY created_at",
            i32::from(recipient)
        )
        .fetch_all(&mut **self.inner())
        .await
        .map_err(into_domain)?;
        Ok(vec_into(rows))
    }

    async fn notification_delete(
        &mut self,
        id: NotificationId,
        recipient: UserId,
    ) -> TbResult<Option<NotificationId>> {
        // The recipient guard: filter by recipient so a non-recipient deletes
        // nothing (rows_affected == 0 → None, no existence leak).
        let id_uuid: Uuid = id.into();
        let result = sqlx::query!(
            "DELETE FROM notifications WHERE id = $1 AND recipient = $2",
            id_uuid,
            i32::from(recipient)
        )
        .execute(&mut **self.inner())
        .await
        .map_err(into_domain)?;
        Ok(if result.rows_affected() > 0 {
            Some(id)
        } else {
            None
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn date() -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(1700000000).unwrap()
    }

    fn uuid() -> Uuid {
        Uuid::from_str("018f9c2e-4b3a-7000-8000-000000000001").unwrap()
    }

    /// Builds a DB row from a `NotificationKind` by writing its data to the
    /// row's columns (the create path's column extraction), so the row→domain
    /// mapping is tested against a realistic row.
    fn db_notification(kind: NotificationKind) -> DbNotification {
        let cols = kind_to_cols(&kind);
        DbNotification {
            id: uuid(),
            recipient: 1,
            lifecycle: "persistent".to_string(),
            kind: kind.name().to_string(),
            subscription_id: cols.subscription_id,
            part_id: cols.part_id,
            message: Some("test".to_string()),
            shop_id: cols.shop_id,
            shop_name: cols.shop_name,
            part_name: cols.part_name,
            state: "new".to_string(),
            created_at: date(),
        }
    }

    #[test]
    fn notification_db_roundtrip_sub_request() {
        let kind = NotificationKind::SubRequest {
            subscription_id: SubscriptionId::from(42),
            shop_id: ShopId::from(1),
            shop_name: "Bike Barn".to_string(),
        };
        let domain = Notification::from(db_notification(kind.clone()));
        assert_eq!(domain.kind, kind);
        assert_eq!(domain.recipient, UserId::from(1));
        assert_eq!(domain.lifecycle, NotificationLifecycle::Persistent);
        assert_eq!(domain.state, NotificationState::New);
        assert_eq!(domain.message, Some("test".to_string()));
    }

    #[test]
    fn notification_db_roundtrip_sub_response() {
        let kind = NotificationKind::SubResponse {
            subscription_id: SubscriptionId::from(7),
            shop_id: ShopId::from(1),
            shop_name: "Test Shop".to_string(),
        };
        let domain = Notification::from(db_notification(kind.clone()));
        assert_eq!(domain.kind, kind);
    }

    #[test]
    fn notification_db_roundtrip_part_registered() {
        let kind = NotificationKind::PartRegistered {
            part_id: PartId::from(7),
            shop_id: ShopId::from(1),
            shop_name: "Bike Barn".to_string(),
            part_name: "Main Bike".to_string(),
        };
        let domain = Notification::from(db_notification(kind.clone()));
        assert_eq!(domain.kind, kind);
    }

    #[test]
    fn notification_db_roundtrip_stubs_skipped() {
        let domain = Notification::from(db_notification(NotificationKind::StubsSkipped));
        assert_eq!(domain.kind, NotificationKind::StubsSkipped);
    }

    #[test]
    fn notification_db_roundtrip_transient_lifecycle() {
        let mut db = db_notification(NotificationKind::PartRegistered {
            part_id: PartId::from(7),
            shop_id: ShopId::from(1),
            shop_name: "Bike Barn".to_string(),
            part_name: "Main Bike".to_string(),
        });
        db.lifecycle = "transient".to_string();
        let domain = Notification::from(db);
        assert_eq!(domain.lifecycle, NotificationLifecycle::Transient);
    }

    #[test]
    fn notification_db_roundtrip_seen_state() {
        let mut db = db_notification(NotificationKind::SubRequest {
            subscription_id: SubscriptionId::from(42),
            shop_id: ShopId::from(1),
            shop_name: "Bike Barn".to_string(),
        });
        db.state = "seen".to_string();
        let domain = Notification::from(db);
        assert_eq!(domain.state, NotificationState::Seen);
    }

    #[test]
    fn lifecycle_from_str_roundtrip() {
        assert_eq!(
            "persistent".parse::<NotificationLifecycle>().unwrap(),
            NotificationLifecycle::Persistent
        );
        assert_eq!(
            "transient".parse::<NotificationLifecycle>().unwrap(),
            NotificationLifecycle::Transient
        );
    }

    #[test]
    fn state_from_str_roundtrip() {
        assert_eq!(
            "new".parse::<NotificationState>().unwrap(),
            NotificationState::New
        );
        assert_eq!(
            "seen".parse::<NotificationState>().unwrap(),
            NotificationState::Seen
        );
    }

    #[test]
    fn kind_to_cols_sub_request() {
        let cols = kind_to_cols(&NotificationKind::SubRequest {
            subscription_id: SubscriptionId::from(9),
            shop_id: ShopId::from(3),
            shop_name: "Bike Barn".to_string(),
        });
        assert_eq!(cols.subscription_id, Some(9));
        assert_eq!(cols.part_id, None);
        assert_eq!(cols.shop_id, Some(3));
        assert_eq!(cols.shop_name.as_deref(), Some("Bike Barn"));
        assert_eq!(cols.part_name, None);
    }

    #[test]
    fn kind_to_cols_part_registered() {
        let cols = kind_to_cols(&NotificationKind::PartRegistered {
            part_id: PartId::from(5),
            shop_id: ShopId::from(3),
            shop_name: "Bike Barn".to_string(),
            part_name: "Main Bike".to_string(),
        });
        assert_eq!(cols.subscription_id, None);
        assert_eq!(cols.part_id, Some(5));
        assert_eq!(cols.shop_id, Some(3));
        assert_eq!(cols.shop_name.as_deref(), Some("Bike Barn"));
        assert_eq!(cols.part_name.as_deref(), Some("Main Bike"));
    }

    #[test]
    fn kind_to_cols_stubs_skipped_writes_nothing() {
        let cols = kind_to_cols(&NotificationKind::StubsSkipped);
        assert_eq!(cols.subscription_id, None);
        assert_eq!(cols.part_id, None);
        assert_eq!(cols.shop_id, None);
        assert_eq!(cols.shop_name, None);
        assert_eq!(cols.part_name, None);
    }
}
