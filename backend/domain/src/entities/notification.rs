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

//! This module contains the domain logic for notifications.
//!
//! A [`Notification`] is a message addressed to a single recipient, created
//! as a side effect of a domain operation — never directly by the user.
//! It has a kind and a lifecycle.
//!
//! **Lifecycles:**
//! - **Persistent** (subscription kinds): a read marks it `seen` and it stays
//!   in the history.
//! - **Transient** (part kinds): a read deletes the row, and the frame
//!   carries its tombstone.
//!
//! Notifications ride the [`Summary`] as its own map (the tenth,
//! `notifications`): the operation's transaction creates the row and adds it
//! to the returned `Summary`, like any other side effect.

use crate::{
    Error, IdKeyed, NotificationStore, PartId, ShopId, SubscriptionId, Summary, TbResult, UserId,
};
use derive_more::{Display, From, Into};
use serde::{Deserialize, Serialize};
use serde_with::serde_as;
use time::OffsetDateTime;
use uuid::Uuid;

/// A message addressed to a single recipient, created as a side effect of a
/// domain operation — never directly by the user.
///
/// The `lifecycle` is not stored: it is derived from the `kind` at
/// serialization time (subscription kinds are persistent, part kinds and
/// stubs-skipped are transient).
#[derive(Clone, Debug, PartialEq)]
pub struct Notification {
    /// The primary key
    pub id: NotificationId,
    /// The recipient
    pub recipient: UserId,
    /// The kind of notification: carries the entity/shop/part data inline.
    /// Flattened into the JSON: `kind` is the tag string, `data` the payload.
    pub kind: NotificationKind,
    /// Optional user-generated text (e.g. a rejection reply)
    pub message: Option<String>,
    /// The read state
    pub state: NotificationState,
    /// When the notification was created
    pub created_at: OffsetDateTime,
}

/// Wire representation for serialization: adds the derived `lifecycle` field
/// and flattens the `kind` into the top-level JSON.
#[derive(Serialize)]
#[serde_as]
struct NotificationWire {
    id: NotificationId,
    recipient: UserId,
    lifecycle: NotificationLifecycle,
    #[serde(flatten)]
    kind: NotificationKind,
    message: Option<String>,
    state: NotificationState,
    #[serde_as(as = "Rfc3339")]
    created_at: OffsetDateTime,
}

impl Serialize for Notification {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        NotificationWire {
            id: self.id,
            recipient: self.recipient,
            lifecycle: self.kind.lifecycle(),
            kind: self.kind.clone(),
            message: self.message.clone(),
            state: self.state,
            created_at: self.created_at,
        }
        .serialize(serializer)
    }
}

/// Wire representation for deserialization: accepts the `lifecycle` field
/// from the wire but discards it (it is derived from `kind`).
#[derive(Deserialize)]
#[serde_as]
struct NotificationWireDe {
    id: NotificationId,
    recipient: UserId,
    lifecycle: NotificationLifecycle,
    #[serde(flatten)]
    kind: NotificationKind,
    message: Option<String>,
    state: NotificationState,
    #[serde_as(as = "Rfc3339")]
    created_at: OffsetDateTime,
}

impl<'de> Deserialize<'de> for Notification {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = NotificationWireDe::deserialize(deserializer)?;
        // The lifecycle is derived from the kind; the wire value is discarded.
        let _ = wire.lifecycle;
        Ok(Notification {
            id: wire.id,
            recipient: wire.recipient,
            kind: wire.kind,
            message: wire.message,
            state: wire.state,
            created_at: wire.created_at,
        })
    }
}

impl IdKeyed for Notification {
    type Key = NotificationId;
    fn key(&self) -> Self::Key {
        self.id
    }
}

/// The notification's primary key: a Uuid v7.
#[derive(Clone, Copy, Debug, Display, From, Into, Hash, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationId(Uuid);

impl std::str::FromStr for NotificationId {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        s.parse::<Uuid>().map(Self).map_err(|e| e.to_string())
    }
}

impl NotificationId {
    /// Mints a fresh v7 id.
    #[cfg(test)]
    pub(crate) fn new() -> Self {
        Uuid::now_v7().into()
    }

    /// Read a notification: applies its lifecycle (persistent → mark seen,
    /// transient → delete) and returns the [`Summary`] carrying the result.
    ///
    /// The recipient guard (ADR-0008): the store filters by recipient, so a
    /// non-recipient gets `None` → `NotFound` (no existence leak).
    ///
    /// A persistent notification is upserted into the summary (now `seen`);
    /// a transient notification is deleted and its id tombstoned.
    pub(crate) async fn read(
        self,
        recipient: UserId,
        store: &mut impl NotificationStore,
    ) -> TbResult<Summary> {
        let notification = store
            .notification_read(self, recipient)
            .await?
            .ok_or_else(|| Error::NotFound(self.to_string()))?;
        let mut summary = Summary::default();
        match notification.kind.lifecycle() {
            NotificationLifecycle::Persistent => {
                summary.notifications.upsert(notification);
            }
            NotificationLifecycle::Transient => {
                summary.notifications.tombstone(notification.id);
            }
        }
        Ok(summary)
    }

    /// Delete a notification: removes the row and returns the [`Summary`]
    /// carrying its tombstone.
    ///
    /// The recipient guard (ADR-0008): the store filters by recipient, so a
    /// non-recipient gets `None` → `NotFound` (no existence leak). Applies to
    /// any of the recipient's notifications, transient or persistent —
    /// `read` is the lifecycle-aware path, `delete` is the removal.
    pub(crate) async fn delete(
        self,
        recipient: UserId,
        store: &mut impl NotificationStore,
    ) -> TbResult<Summary> {
        let deleted = store
            .notification_delete(self, recipient)
            .await?
            .ok_or_else(|| Error::NotFound(self.to_string()))?;
        let mut summary = Summary::default();
        summary.notifications.tombstone(deleted);
        Ok(summary)
    }
}

/// The notification's lifecycle: decides what a read does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NotificationLifecycle {
    /// A read deletes the row; the frame carries its tombstone.
    Transient,
    /// A read marks it `seen`; it stays in the history.
    Persistent,
}

/// The kind of notification: the entity/shop/part data rides the variant.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "data", rename_all = "snake_case")]
pub enum NotificationKind {
    /// A subscription request was made.
    SubRequest {
        subscription_id: SubscriptionId,
        shop_id: ShopId,
        shop_name: String,
    },
    /// A subscription request was responded to (approved or rejected).
    SubResponse { subscription_id: SubscriptionId },
    /// A subscription was cancelled.
    SubCancelled {
        subscription_id: SubscriptionId,
        shop_id: ShopId,
        shop_name: String,
    },
    /// A part was registered to a shop.
    PartRegistered {
        part_id: PartId,
        shop_id: ShopId,
        shop_name: String,
        part_name: String,
    },
    /// A part was unregistered from a shop.
    PartUnregistered {
        part_id: PartId,
        shop_id: ShopId,
        shop_name: String,
        part_name: String,
    },
    /// Stub activities (Strava-sourced, no data) were skipped during a sync
    /// (spec #764): the `message` carries the skip count.
    StubsSkipped,
}

impl NotificationKind {
    /// The kind's wire name (e.g. "sub_request").
    pub const fn name(&self) -> &'static str {
        match self {
            Self::SubRequest { .. } => "sub_request",
            Self::SubResponse { .. } => "sub_response",
            Self::SubCancelled { .. } => "sub_cancelled",
            Self::PartRegistered { .. } => "part_registered",
            Self::PartUnregistered { .. } => "part_unregistered",
            Self::StubsSkipped => "stubs_skipped",
        }
    }

    /// The lifecycle this kind implies: subscription kinds are persistent,
    /// part kinds and stubs-skipped are transient.
    pub const fn lifecycle(&self) -> NotificationLifecycle {
        match self {
            Self::SubRequest { .. } => NotificationLifecycle::Persistent,
            Self::SubResponse { .. } => NotificationLifecycle::Persistent,
            Self::SubCancelled { .. } => NotificationLifecycle::Persistent,
            Self::PartRegistered { .. } => NotificationLifecycle::Transient,
            Self::PartUnregistered { .. } => NotificationLifecycle::Transient,
            Self::StubsSkipped => NotificationLifecycle::Transient,
        }
    }
}

/// The read state of a notification.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NotificationState {
    /// Not yet read.
    New,
    /// Read (persistent only; transient rows are deleted on read).
    Seen,
}

impl std::str::FromStr for NotificationState {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "new" => Ok(Self::New),
            "seen" => Ok(Self::Seen),
            _ => Err(format!("unknown state: {s}")),
        }
    }
}

impl Notification {
    /// Read all of a user's notifications: applies each one's lifecycle
    /// (persistent → mark seen, transient → delete) and returns the
    /// [`Summary`] carrying the results.
    ///
    /// Persistent notifications are upserted (now `seen`); transient
    /// notifications are deleted and their ids tombstoned.
    pub(crate) async fn read_all(
        recipient: UserId,
        store: &mut impl NotificationStore,
    ) -> TbResult<Summary> {
        let notifications = store.notification_read_all(recipient).await?;
        let mut summary = Summary::default();
        for notification in notifications {
            match notification.kind.lifecycle() {
                NotificationLifecycle::Persistent => {
                    summary.notifications.upsert(notification);
                }
                NotificationLifecycle::Transient => {
                    summary.notifications.tombstone(notification.id);
                }
            }
        }
        Ok(summary)
    }

    /// Creates a notification: the store assigns the id and timestamps it.
    /// This is the single door every side-effecting operation uses to create
    /// a notification (ADR-0012) — notification creation lives here, not in
    /// the calling entity. `pub` (not `pub(crate)`) because a provider's
    /// entity-op door forwards to it (the icu stub-skip notice, spec #764).
    pub async fn create(
        recipient: UserId,
        kind: NotificationKind,
        message: Option<String>,
        store: &mut impl NotificationStore,
    ) -> TbResult<Notification> {
        store.notification_create(recipient, kind, message).await
    }

    /// All of a user's notifications as a plain list (no lifecycle applied).
    /// The session-less read used by the summary assembly (ADR-0012): the
    /// caller already owns the recipient's data, so no ownership check.
    pub(crate) async fn all_for_user(
        recipient: UserId,
        store: &mut impl NotificationStore,
    ) -> TbResult<Vec<Notification>> {
        store.notification_all_for_user(recipient).await
    }
}

#[cfg(test)]
mod notification_tests;
