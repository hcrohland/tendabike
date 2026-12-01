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

//! This module contains the tb_domain logic for shops in the Tendabike system.
//!
//! A `Shop` represents a collection of bikes owned by a shop owner. Users can register
//! their bikes to a shop, delegating maintenance to the shop owner.

use std::collections::HashMap;

use derive_more::{Display, From, Into};
use serde_derive::{Deserialize, Serialize};
use serde_with::serde_as;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

#[cfg(test)]
use crate::{
    Attachment, MAX_TIME, NotificationId, NotificationState, PartTypeId, Usage, UsageId,
    attach_assembly, detach_assembly,
};
use crate::{
    AttachmentStore, Error, IdKeyed, Notification, NotificationKind, NotificationLifecycle,
    NotificationStore, NotificationSubject, Part, PartId, PartStore, Session, ShopStore, Summary,
    TbResult, UserId, UserPublic, UserStore, is_attached, subparts,
};

pub mod subscription;
pub use subscription::*;

/// The database's representation of a shop.
#[serde_as]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shop {
    /// The primary key
    pub id: ShopId,
    /// The owner of the shop
    pub owner: UserId,
    /// The name of the shop
    pub name: String,
    /// Optional description of the shop
    pub description: Option<String>,
    /// If registration requests need approval
    pub auto_approve: bool,
    /// Creation timestamp
    #[serde_as(as = "Rfc3339")]
    pub created_at: OffsetDateTime,
}

impl IdKeyed for Shop {
    type Key = ShopId;
    fn key(&self) -> Self::Key {
        self.id
    }
}

#[derive(Clone, Copy, Debug, Display, From, Into, Hash, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShopId(i32);

impl ShopId {
    /// Get a shop by ID, checking that the user has access to it (ownership only)
    pub(crate) async fn get(id: i32, user: UserId, store: &mut impl ShopStore) -> TbResult<ShopId> {
        Ok(ShopId(id).check_owner(user, store).await?.id)
    }

    /// Get a shop by ID for read access (owner, or active subscriber)
    pub(crate) async fn get_for_read(
        id: i32,
        user: UserId,
        store: &mut impl ShopStore,
    ) -> TbResult<ShopId> {
        ShopId(id).check_read_access(user, store).await
    }

    /// Check that the user is the shop's owner (a non-owner is `Forbidden`); returns the shop
    pub async fn check_owner(&self, user: UserId, store: &mut impl ShopStore) -> TbResult<Shop> {
        let shop = store.shop_get(*self).await?;
        if user != shop.owner {
            return Err(Error::Forbidden(
                "You must be the shop owner to access this shop".into(),
            ));
        }
        Ok(shop)
    }

    /// Check if the user has read access to this shop (owner, or active subscriber)
    async fn check_read_access(self, user: UserId, store: &mut impl ShopStore) -> TbResult<ShopId> {
        let shop = store.shop_get(self).await?;
        let is_owner = shop.owner == user;

        if is_owner || self.has_subscription(user, store).await? {
            return Ok(self);
        }

        Err(Error::Forbidden("Access denied to shop".into()))
    }

    /// Create a new shop
    pub(crate) async fn create(
        name: String,
        description: Option<String>,
        auto_approve: bool,
        user: UserId,
        store: &mut impl ShopStore,
    ) -> TbResult<Shop> {
        store
            .shop_create(name, description, auto_approve, user)
            .await
    }

    /// Update an existing shop
    pub(crate) async fn update(
        self,
        name: String,
        description: Option<String>,
        auto_approve: bool,
        user: UserId,
        store: &mut impl ShopStore,
    ) -> TbResult<Shop> {
        self.check_owner(user, store).await?;
        store
            .shop_update(self, name, description, auto_approve)
            .await
    }

    /// Delete a shop (only if it has no bikes)
    pub(crate) async fn delete(
        self,
        user: UserId,
        store: &mut (impl PartStore + ShopStore),
    ) -> TbResult<ShopId> {
        self.check_owner(user, store).await?;

        // Check if shop has any bikes
        let parts = Part::for_shop(self, store).await?;
        if !parts.is_empty() {
            return Err(Error::Conflict("Shop still has bikes assigned".into()));
        }

        store.shop_delete(self).await?;
        Ok(self)
    }

    /// Register a part (bike) to this shop
    /// Can be done by shop owner or any user with an active subscription
    /// Automatically registers all currently attached parts (cascading registration)
    /// Returns a Summary with the registered part and its attachments
    ///
    /// Side effect: a `part_registered` (transient) notification to the shop
    /// owner, naming the top-level part (a cascade of attached subparts does
    /// not fan out).
    pub(crate) async fn register_part(
        self,
        part_id: PartId,
        session: &dyn Session,
        store: &mut (impl AttachmentStore + PartStore + ShopStore + NotificationStore),
    ) -> TbResult<Summary> {
        ShopSubscription::check(self, session.user_id(), store).await?;
        let parts = parts_for_register(part_id, session, store).await?;

        // Register the parts to the shop
        let parts = Part::register_to_shop(self, parts, store).await?;
        // The top-level part is last in the list; its name rides the
        // notification as a plain value.
        let part_name = parts.last().map(|p| p.name.clone());

        let mut summary = Summary::default();
        summary.parts.upsert_all(parts);

        // Notify the shop owner (not the actor) — one notification for the
        // top-level part
        let shop = store.shop_get(self).await?;
        let notification = Notification::create(
            shop.owner,
            NotificationLifecycle::Transient,
            NotificationKind::PartRegistered,
            NotificationSubject::Part(part_id),
            None,
            Some(self),
            Some(shop.name.clone()),
            part_name,
            store,
        )
        .await?;
        summary.notifications.upsert(notification);
        summary.shops.upsert(shop);
        Ok(summary)
    }

    async fn has_subscription(
        self,
        user: UserId,
        store: &mut impl ShopStore,
    ) -> Result<bool, Error> {
        Ok(store.subscription_find_active(self, user).await?.is_some())
    }

    /// Unregister a part (bike) from this shop
    /// Can be done by shop owner OR part owner
    /// Returns a Summary with the unregistered part and its attachments
    ///
    /// Side effect: a `part_unregistered` (transient) notification to the
    /// other party (never the actor): the shop owner when the part owner (or
    /// a subscribed user) acts, the part owner when the shop owner acts. No
    /// notification when the actor is both the shop owner and the part owner.
    pub(crate) async fn unregister_part(
        self,
        part_id: PartId,
        session: &dyn Session,
        store: &mut (impl AttachmentStore + PartStore + ShopStore + NotificationStore),
    ) -> TbResult<Summary> {
        let actor = session.user_id();
        let parts = parts_for_register(part_id, session, store).await?;

        let parts = Part::unregister_from_shop(parts, store).await?;
        // The top-level part is last in the list (parts_for_register pushes
        // subparts first, then the top-level part). Its owner is the part
        // owner; its name rides the notification as a plain value.
        let part_owner = parts
            .last()
            .map(|p| p.owner)
            .ok_or_else(|| Error::AnyFailure(anyhow::anyhow!("no parts to unregister")))?;
        let part_name = parts.last().map(|p| p.name.clone());

        let mut summary = Summary::default();
        summary.parts.upsert_all(parts);

        // Notify the other party (never the actor).
        let shop = store.shop_get(self).await?;
        let recipient = if actor == shop.owner {
            // Shop owner acts: notify the part owner (if different).
            (actor != part_owner).then_some(part_owner)
        } else {
            // Part owner (or subscribed user) acts: notify the shop owner.
            Some(shop.owner)
        };
        if let Some(recipient) = recipient {
            let notification = Notification::create(
                recipient,
                NotificationLifecycle::Transient,
                NotificationKind::PartUnregistered,
                NotificationSubject::Part(part_id),
                None,
                Some(self),
                Some(shop.name.clone()),
                part_name,
                store,
            )
            .await?;
            summary.notifications.upsert(notification);
        }
        summary.shops.upsert(shop);
        Ok(summary)
    }

    /// Subscribe a user to this shop.
    ///
    /// Side effects (never notifies the actor of their own action):
    /// - **pending**: a `sub_request` (persistent) notification to the shop
    ///   owner, carrying the request text.
    /// - **auto-approve**: a `sub_response` (persistent) notification to the
    ///   requester, carrying the welcome message.
    pub(crate) async fn subscribe(
        self,
        message: Option<String>,
        user: UserId,
        store: &mut (impl ShopStore + NotificationStore),
    ) -> TbResult<Summary> {
        let shop = store.shop_get(self).await?;
        let sub_id = SubscriptionId::create(self, user, store).await?;

        let notification = if shop.auto_approve {
            let welcome = format!("Welcome to {}", shop.name);
            Notification::create(
                user,
                NotificationLifecycle::Persistent,
                NotificationKind::SubResponse,
                NotificationSubject::Subscription(sub_id),
                Some(welcome),
                None,
                None,
                None,
                store,
            )
            .await?
        } else {
            Notification::create(
                shop.owner,
                NotificationLifecycle::Persistent,
                NotificationKind::SubRequest,
                NotificationSubject::Subscription(sub_id),
                message,
                Some(self),
                Some(shop.name.clone()),
                None,
                store,
            )
            .await?
        };

        let mut summary = Summary::default();
        summary.notifications.upsert(notification);
        summary.shops.upsert(shop);
        Ok(summary)
    }

    /// Approve a pending subscription for this shop (shop owner only).
    ///
    /// Side effect: a `sub_response` (persistent) notification to the
    /// requester, carrying the reply.
    pub(crate) async fn approve_subscription(
        self,
        sub_id: SubscriptionId,
        message: Option<String>,
        user: UserId,
        store: &mut (impl ShopStore + NotificationStore),
    ) -> TbResult<Summary> {
        sub_id.approve(user, store).await?;

        let subscription = store.subscription_get(sub_id).await?;
        let notification = Notification::create(
            subscription.user_id,
            NotificationLifecycle::Persistent,
            NotificationKind::SubResponse,
            NotificationSubject::Subscription(sub_id),
            message,
            None,
            None,
            None,
            store,
        )
        .await?;

        let mut summary = Summary::default();
        summary.notifications.upsert(notification);
        Ok(summary)
    }

    /// Reject a pending subscription for this shop (shop owner only).
    ///
    /// Side effect: a `sub_response` (persistent) notification to the
    /// requester, carrying the reply.
    pub(crate) async fn reject_subscription(
        self,
        sub_id: SubscriptionId,
        message: Option<String>,
        user: UserId,
        store: &mut (impl ShopStore + NotificationStore),
    ) -> TbResult<Summary> {
        sub_id.reject(user, store).await?;

        let subscription = store.subscription_get(sub_id).await?;
        let notification = Notification::create(
            subscription.user_id,
            NotificationLifecycle::Persistent,
            NotificationKind::SubResponse,
            NotificationSubject::Subscription(sub_id),
            message,
            None,
            None,
            None,
            store,
        )
        .await?;

        let mut summary = Summary::default();
        summary.notifications.upsert(notification);
        Ok(summary)
    }

    /// Cancel a subscription for this shop (subscriber only).
    ///
    /// Side effect: a `sub_cancelled` (persistent) notification to the shop
    /// owner.
    pub(crate) async fn cancel_subscription(
        self,
        sub_id: SubscriptionId,
        user: UserId,
        store: &mut (impl PartStore + ShopStore + NotificationStore),
    ) -> TbResult<Summary> {
        sub_id.cancel(user, store).await?;

        let shop = store.shop_get(self).await?;
        let notification = Notification::create(
            shop.owner,
            NotificationLifecycle::Persistent,
            NotificationKind::SubCancelled,
            NotificationSubject::Subscription(sub_id),
            None,
            Some(self),
            Some(shop.name.clone()),
            None,
            store,
        )
        .await?;

        let mut summary = Summary::default();
        summary.notifications.upsert(notification);
        summary.shops.upsert(shop);
        Ok(summary)
    }

    /// Get all parts and their subparts registered to this shop
    /// Can be accessed by shop owner
    pub(crate) async fn get_parts(
        self,
        user: UserId,
        store: &mut (impl PartStore + ShopStore),
    ) -> TbResult<Vec<Part>> {
        // Check if user is shop owner OR has active subscription
        self.check_owner(user, store).await?;

        Part::for_shop(self, store).await
    }

    /// Read a shop from the database
    /// Everybiódy should be able to read this
    pub async fn read(self, store: &mut impl ShopStore) -> TbResult<Shop> {
        store.shop_get(self).await
    }
}

async fn parts_for_register(
    part_id: PartId,
    session: &dyn Session,
    store: &mut (impl AttachmentStore + PartStore + ShopStore),
) -> TbResult<Vec<PartId>> {
    part_id.checkuser(session, store).await?;
    let time = OffsetDateTime::now_utc();
    if is_attached(part_id, time, store).await? {
        return Err(Error::BadRequest(
            "You can only register parts which are not attached".to_string(),
        ));
    };
    let mut parts = subparts(part_id, time, store).await?;
    parts.push(part_id);
    Ok(parts)
}

impl Shop {
    /// Get all shops for a user
    pub(crate) async fn get_all_for_user(
        user: &UserId,
        store: &mut impl ShopStore,
    ) -> TbResult<Vec<Shop>> {
        store.shops_get_all_for_user(*user).await
    }

    /// Search for shops by name (for users to find shops to request registration)
    pub(crate) async fn search(query: &str, store: &mut impl ShopStore) -> TbResult<Vec<Shop>> {
        store.shops_search(query).await
    }

    /// Convert a list of shops to shops with owner information.
    ///
    /// `caller` is the pre-fetched [`UserPublic`] of the calling user
    /// (the `user` argument): when `Some`, it is reused for the caller's
    /// own shops instead of re-reading the row.
    pub(crate) async fn get_users(
        shops: &Vec<Shop>,
        user: &UserId,
        caller: Option<UserPublic>,
        store: &mut (impl ShopStore + UserStore),
    ) -> TbResult<Vec<UserPublic>> {
        let mut result: HashMap<UserId, UserPublic> = HashMap::new();
        for shop in shops {
            let owner = if *user == shop.owner {
                if let Some(ref c) = caller {
                    c.clone()
                } else {
                    shop.owner.get_public(store).await?
                }
            } else {
                shop.owner.get_public(store).await?
            };
            result.insert(owner.id, owner);
            if *user == shop.owner {
                shop.add_subscribers(&mut result, store).await?;
            }
        }
        Ok(result.into_values().collect())
    }

    async fn add_subscribers(
        &self,
        result: &mut HashMap<UserId, UserPublic>,
        store: &mut (impl ShopStore + UserStore),
    ) -> TbResult<()> {
        for subscription in ShopSubscription::get_for_shop(self.id, store).await? {
            let user = subscription.user_id.get_public(store).await?;
            result.insert(user.id, user);
        }
        Ok(())
    }
}

#[cfg(test)]
mod shop_tests;
