use super::*;
use crate::test_support::MockStore;
use crate::test_support::fixtures::sample_purchase_date;
use crate::{
    Notification, NotificationId, NotificationKind, NotificationLifecycle, NotificationState,
    OnboardingStatus, Part, PartId, PartTypeId, Summary, UsageId, User,
};

/// A canned `Shop` row: the minimal shape the domain logic needs (id, owner,
/// name, auto_approve).
fn shop_row(id: ShopId, owner: UserId, name: &str, auto_approve: bool) -> Shop {
    Shop {
        id,
        owner,
        name: name.to_string(),
        description: None,
        auto_approve,
        created_at: sample_purchase_date(),
    }
}

/// A canned `ShopSubscription` row: the minimal shape the domain logic needs.
fn sub_row(
    id: SubscriptionId,
    shop_id: ShopId,
    user_id: UserId,
    status: SubscriptionStatus,
) -> ShopSubscription {
    let t = sample_purchase_date();
    ShopSubscription {
        id,
        shop_id,
        user_id,
        status,
        created_at: t,
        updated_at: t,
    }
}

/// A canned `Part` row: the minimal shape the domain logic needs (id + owner).
fn part_row(id: PartId, owner: UserId) -> Part {
    Part {
        id,
        owner,
        what: PartTypeId::from(1),
        name: "Test Bike".to_string(),
        vendor: "Trek".to_string(),
        model: "Marlin".to_string(),
        purchase: sample_purchase_date(),
        last_used: sample_purchase_date(),
        disposed_at: None,
        usage: UsageId::new(),
        source: None,
        shop: None,
    }
}

/// A canned `Notification` row for testing.
fn notification_row(
    recipient: UserId,
    lifecycle: NotificationLifecycle,
    kind: NotificationKind,
    message: Option<String>,
) -> Notification {
    Notification {
        id: NotificationId::new(),
        recipient,
        lifecycle,
        kind,
        message,
        state: NotificationState::New,
        created_at: sample_purchase_date(),
    }
}

/// Extract the sole notification from a `Summary` (panics if not exactly one).
fn sole_notification(summary: &Summary) -> Notification {
    let live = summary.notifications.live();
    assert_eq!(
        live.len(),
        1,
        "expected exactly one notification, got {}",
        live.len()
    );
    live[0].clone()
}

// === Create ===

/// Auto-approve shops create the subscription, then flip it to Active: the
/// domain logic runs over the canned store rows.
/// Side effect: a `sub_response` (persistent) notification to the requester.
#[tokio::test]
async fn subscription_create_auto_approve_active() -> TbResult<()> {
    let shop = ShopId::from(1);
    let subscriber = UserId::from(1);
    let owner = UserId::from(2);
    let welcome = "Welcome to Bike Barn".to_string();
    let welcome_clone = welcome.clone();
    let pending = sub_row(
        SubscriptionId::from(1),
        shop,
        subscriber,
        SubscriptionStatus::Pending,
    );
    let active = sub_row(
        SubscriptionId::from(1),
        shop,
        subscriber,
        SubscriptionStatus::Active,
    );
    let notification = notification_row(
        subscriber,
        NotificationLifecycle::Persistent,
        NotificationKind::SubResponse {
            subscription_id: SubscriptionId::from(1),
            shop_id: ShopId::from(1),
            shop_name: "Bike Barn".to_string(),
        },
        Some(welcome_clone.clone()),
    );

    let mut store = MockStore::new();
    store
        .expect_shop_get()
        .returning(move |_| Ok(shop_row(shop, owner, "Bike Barn", true)));
    store
        .expect_subscription_find_pending()
        .returning(|_, _| Ok(None));
    store
        .expect_subscription_find_active()
        .returning(|_, _| Ok(None));
    store
        .expect_subscription_create()
        .returning(move |_, _| Ok(pending.clone()));
    store
        .expect_subscription_approve()
        .returning(move |_, _| Ok(active.clone()));
    store
        .expect_notification_create()
        .returning(move |recipient, lifecycle, kind, message| {
            assert_eq!(recipient, subscriber);
            assert_eq!(lifecycle, NotificationLifecycle::Persistent);
            assert_eq!(
                kind,
                NotificationKind::SubResponse {
                    subscription_id: SubscriptionId::from(1),
                    shop_id: ShopId::from(1),
                    shop_name: "Bike Barn".to_string(),
                }
            );
            assert_eq!(message, Some(welcome_clone.clone()));
            Ok(notification.clone())
        });

    let summary = shop.subscribe(None, subscriber, &mut store).await?;

    let notification = sole_notification(&summary);
    assert_eq!(notification.recipient, subscriber);
    assert_eq!(notification.lifecycle, NotificationLifecycle::Persistent);
    assert_eq!(
        notification.kind,
        NotificationKind::SubResponse {
            subscription_id: SubscriptionId::from(1),
            shop_id: ShopId::from(1),
            shop_name: "Bike Barn".to_string(),
        }
    );
    assert_eq!(notification.message, Some(welcome));
    Ok(())
}

/// A pending (non-auto-approve) subscription creates a `sub_request`
/// (persistent) notification to the shop owner — never to the actor.
#[tokio::test]
async fn subscription_create_pending_notifies_shop_owner() -> TbResult<()> {
    let shop = ShopId::from(1);
    let subscriber = UserId::from(1);
    let owner = UserId::from(2);
    let request = "I'd like to register my bike".to_string();
    let request_clone = request.clone();
    let pending = sub_row(
        SubscriptionId::from(1),
        shop,
        subscriber,
        SubscriptionStatus::Pending,
    );
    let notification = notification_row(
        owner,
        NotificationLifecycle::Persistent,
        NotificationKind::SubRequest {
            subscription_id: SubscriptionId::from(1),
            shop_id: shop,
            shop_name: "Bike Barn".to_string(),
        },
        Some(request_clone.clone()),
    );

    let mut store = MockStore::new();
    store
        .expect_shop_get()
        .returning(move |_| Ok(shop_row(shop, owner, "Bike Barn", false)));
    store
        .expect_subscription_find_pending()
        .returning(|_, _| Ok(None));
    store
        .expect_subscription_find_active()
        .returning(|_, _| Ok(None));
    store
        .expect_subscription_create()
        .returning(move |_, _| Ok(pending.clone()));
    store
        .expect_notification_create()
        .returning(move |recipient, lifecycle, kind, message| {
            assert_eq!(recipient, owner);
            assert_eq!(lifecycle, NotificationLifecycle::Persistent);
            assert_eq!(
                kind,
                NotificationKind::SubRequest {
                    subscription_id: SubscriptionId::from(1),
                    shop_id: shop,
                    shop_name: "Bike Barn".to_string(),
                }
            );
            assert_eq!(message, Some(request_clone.clone()));
            Ok(notification.clone())
        });

    let summary = shop
        .subscribe(Some(request.clone()), subscriber, &mut store)
        .await?;

    let notification = sole_notification(&summary);
    assert_eq!(notification.recipient, owner);
    assert_eq!(notification.lifecycle, NotificationLifecycle::Persistent);
    assert_eq!(
        notification.kind,
        NotificationKind::SubRequest {
            subscription_id: SubscriptionId::from(1),
            shop_id: shop,
            shop_name: "Bike Barn".to_string(),
        }
    );
    assert_eq!(notification.message, Some(request));
    // The subscription request names the shop, so it rides in the summary
    // and the frame routes to the shop's stream.
    assert_eq!(summary.shops.len(), 1);
    assert_eq!(summary.shops.get(&shop).unwrap().owner, owner);
    Ok(())
}

/// A pending subscription already on the (shop, user) pair is a conflict.
#[tokio::test]
async fn subscription_create_dup_pending_conflict() -> TbResult<()> {
    let shop = ShopId::from(1);
    let subscriber = UserId::from(1);
    let existing = sub_row(
        SubscriptionId::from(1),
        shop,
        subscriber,
        SubscriptionStatus::Pending,
    );

    let mut store = MockStore::new();
    store
        .expect_shop_get()
        .returning(move |_| Ok(shop_row(shop, UserId::from(2), "Bike Barn", false)));
    store
        .expect_subscription_find_pending()
        .returning(move |_, _| Ok(Some(existing.clone())));

    let result = shop.subscribe(None, subscriber, &mut store).await;
    assert!(matches!(result, Err(Error::Conflict(_))));
    Ok(())
}

/// An active subscription already on the (shop, user) pair is a conflict.
#[tokio::test]
async fn subscription_create_dup_active_conflict() -> TbResult<()> {
    let shop = ShopId::from(1);
    let subscriber = UserId::from(1);
    let active = sub_row(
        SubscriptionId::from(1),
        shop,
        subscriber,
        SubscriptionStatus::Active,
    );

    let mut store = MockStore::new();
    store
        .expect_shop_get()
        .returning(move |_| Ok(shop_row(shop, UserId::from(2), "Bike Barn", false)));
    store
        .expect_subscription_find_pending()
        .returning(|_, _| Ok(None));
    store
        .expect_subscription_find_active()
        .returning(move |_, _| Ok(Some(active.clone())));

    let result = shop.subscribe(None, subscriber, &mut store).await;
    assert!(matches!(result, Err(Error::Conflict(_))));
    Ok(())
}

// === checkuser ===

/// The subscriber can access their own subscription.
#[tokio::test]
async fn subscription_checkuser_subscriber_ok() -> TbResult<()> {
    let shop = ShopId::from(1);
    let subscriber = UserId::from(1);
    let sub = sub_row(
        SubscriptionId::from(1),
        shop,
        subscriber,
        SubscriptionStatus::Pending,
    );

    let mut store = MockStore::new();
    let sub_owned = sub.clone();
    store
        .expect_subscription_get()
        .returning(move |_| Ok(sub_owned.clone()));

    let result = sub.id.checkuser(subscriber, &mut store).await;
    assert!(result.is_ok());
    Ok(())
}

/// The shop owner can access a subscription for their shop.
#[tokio::test]
async fn subscription_checkuser_shop_owner_ok() -> TbResult<()> {
    let shop = ShopId::from(1);
    let subscriber = UserId::from(1);
    let owner = UserId::from(2);
    let sub = sub_row(
        SubscriptionId::from(1),
        shop,
        subscriber,
        SubscriptionStatus::Pending,
    );

    let mut store = MockStore::new();
    let sub_owned = sub.clone();
    store
        .expect_subscription_get()
        .returning(move |_| Ok(sub_owned.clone()));
    store
        .expect_shop_get()
        .returning(move |_| Ok(shop_row(shop, owner, "Bike Barn", false)));

    let result = sub.id.checkuser(owner, &mut store).await;
    assert!(result.is_ok());
    Ok(())
}

/// A stranger (neither subscriber nor shop owner) is forbidden.
#[tokio::test]
async fn subscription_checkuser_stranger_forbidden() -> TbResult<()> {
    let shop = ShopId::from(1);
    let subscriber = UserId::from(1);
    let owner = UserId::from(2);
    let stranger = UserId::from(3);
    let sub = sub_row(
        SubscriptionId::from(1),
        shop,
        subscriber,
        SubscriptionStatus::Pending,
    );

    let mut store = MockStore::new();
    let sub_owned = sub.clone();
    store
        .expect_subscription_get()
        .returning(move |_| Ok(sub_owned.clone()));
    store
        .expect_shop_get()
        .returning(move |_| Ok(shop_row(shop, owner, "Bike Barn", false)));

    let result = sub.id.checkuser(stranger, &mut store).await;
    assert!(matches!(result, Err(Error::Forbidden(_))));
    Ok(())
}

// === approve / reject ===

/// Only the shop owner can approve: a non-owner is forbidden, the owner
/// approves and the domain logic flips the status to Active.
/// Side effect: a `sub_response` (persistent) notification to the requester.
#[tokio::test]
async fn subscription_approve_owner_only() -> TbResult<()> {
    let shop = ShopId::from(1);
    let subscriber = UserId::from(1);
    let owner = UserId::from(2);
    let sub = sub_row(
        SubscriptionId::from(1),
        shop,
        subscriber,
        SubscriptionStatus::Pending,
    );
    let notification = notification_row(
        subscriber,
        NotificationLifecycle::Persistent,
        NotificationKind::SubResponse {
            subscription_id: SubscriptionId::from(1),
            shop_id: ShopId::from(1),
            shop_name: "Bike Barn".to_string(),
        },
        Some("Welcome!".to_string()),
    );

    let mut store = MockStore::new();
    let sub_owned = sub.clone();
    store
        .expect_subscription_get()
        .returning(move |_| Ok(sub_owned.clone()));
    store
        .expect_shop_get()
        .returning(move |_| Ok(shop_row(shop, owner, "Bike Barn", false)));
    store.expect_subscription_approve().returning(move |_, _| {
        Ok(sub_row(
            SubscriptionId::from(1),
            shop,
            subscriber,
            SubscriptionStatus::Active,
        ))
    });
    store
        .expect_notification_create()
        .returning(move |recipient, lifecycle, kind, message| {
            assert_eq!(recipient, subscriber);
            assert_eq!(lifecycle, NotificationLifecycle::Persistent);
            assert_eq!(
                kind,
                NotificationKind::SubResponse {
                    subscription_id: SubscriptionId::from(1),
                    shop_id: ShopId::from(1),
                    shop_name: "Bike Barn".to_string(),
                }
            );
            assert_eq!(message, Some("Welcome!".to_string()));
            Ok(notification.clone())
        });

    // Non-owner cannot approve
    let denied = shop
        .approve_subscription(sub.id, None, subscriber, &mut store)
        .await;
    assert!(matches!(denied, Err(Error::Forbidden(_))));

    // Owner can approve
    let summary = shop
        .approve_subscription(sub.id, Some("Welcome!".to_string()), owner, &mut store)
        .await?;
    let notification = sole_notification(&summary);
    assert_eq!(notification.recipient, subscriber);
    assert_eq!(
        notification.kind,
        NotificationKind::SubResponse {
            subscription_id: SubscriptionId::from(1),
            shop_id: ShopId::from(1),
            shop_name: "Bike Barn".to_string(),
        }
    );
    assert_eq!(notification.message, Some("Welcome!".into()));
    Ok(())
}

/// Approve is a no-op on an already-active (auto-approved) subscription: a
/// conflict, not a re-approval.
#[tokio::test]
async fn subscription_approve_pending_only() -> TbResult<()> {
    let shop = ShopId::from(1);
    let owner = UserId::from(2);
    // Already active (auto-approved)
    let sub = sub_row(
        SubscriptionId::from(1),
        shop,
        owner,
        SubscriptionStatus::Active,
    );

    let mut store = MockStore::new();
    let sub_owned = sub.clone();
    store
        .expect_subscription_get()
        .returning(move |_| Ok(sub_owned.clone()));
    store
        .expect_shop_get()
        .returning(move |_| Ok(shop_row(shop, owner, "Bike Barn", true)));

    let result = shop
        .approve_subscription(sub.id, None, owner, &mut store)
        .await;
    assert!(matches!(result, Err(Error::Conflict(_))));
    Ok(())
}

/// Only the shop owner can reject; the domain logic flips the status to
/// Rejected.
/// Side effect: a `sub_response` (persistent) notification to the requester.
#[tokio::test]
async fn subscription_reject_owner_only() -> TbResult<()> {
    let shop = ShopId::from(1);
    let subscriber = UserId::from(1);
    let owner = UserId::from(2);
    let sub = sub_row(
        SubscriptionId::from(1),
        shop,
        subscriber,
        SubscriptionStatus::Pending,
    );
    let notification = notification_row(
        subscriber,
        NotificationLifecycle::Persistent,
        NotificationKind::SubResponse {
            subscription_id: SubscriptionId::from(1),
            shop_id: ShopId::from(1),
            shop_name: "Bike Barn".to_string(),
        },
        Some("Nope".to_string()),
    );

    let mut store = MockStore::new();
    let sub_owned = sub.clone();
    store
        .expect_subscription_get()
        .returning(move |_| Ok(sub_owned.clone()));
    store
        .expect_shop_get()
        .returning(move |_| Ok(shop_row(shop, owner, "Bike Barn", false)));
    store.expect_subscription_approve().returning(move |_, _| {
        Ok(sub_row(
            SubscriptionId::from(1),
            shop,
            subscriber,
            SubscriptionStatus::Rejected,
        ))
    });
    store
        .expect_notification_create()
        .returning(move |recipient, lifecycle, kind, message| {
            assert_eq!(recipient, subscriber);
            assert_eq!(lifecycle, NotificationLifecycle::Persistent);
            assert_eq!(
                kind,
                NotificationKind::SubResponse {
                    subscription_id: SubscriptionId::from(1),
                    shop_id: ShopId::from(1),
                    shop_name: "Bike Barn".to_string(),
                }
            );
            assert_eq!(message, Some("Nope".to_string()));
            Ok(notification.clone())
        });

    let summary = shop
        .reject_subscription(sub.id, Some("Nope".to_string()), owner, &mut store)
        .await?;
    let notification = sole_notification(&summary);
    assert_eq!(notification.recipient, subscriber);
    assert_eq!(
        notification.kind,
        NotificationKind::SubResponse {
            subscription_id: SubscriptionId::from(1),
            shop_id: ShopId::from(1),
            shop_name: "Bike Barn".to_string(),
        }
    );
    assert_eq!(notification.message, Some("Nope".into()));
    Ok(())
}

/// A non-owner cannot reject a subscription.
#[tokio::test]
async fn subscription_reject_non_owner_forbidden() -> TbResult<()> {
    let shop = ShopId::from(1);
    let subscriber = UserId::from(1);
    let owner = UserId::from(2);
    let sub = sub_row(
        SubscriptionId::from(1),
        shop,
        subscriber,
        SubscriptionStatus::Pending,
    );

    let mut store = MockStore::new();
    let sub_owned = sub.clone();
    store
        .expect_subscription_get()
        .returning(move |_| Ok(sub_owned.clone()));
    store
        .expect_shop_get()
        .returning(move |_| Ok(shop_row(shop, owner, "Bike Barn", false)));

    let result = shop
        .reject_subscription(sub.id, None, subscriber, &mut store)
        .await;
    assert!(matches!(result, Err(Error::Forbidden(_))));
    Ok(())
}

// === cancel ===

/// Only the subscriber can cancel: the shop owner is forbidden, the
/// subscriber cancels, and the (deleted) subscription is no longer readable.
/// Side effect: a `sub_cancelled` (persistent) notification to the shop owner.
#[tokio::test]
async fn subscription_cancel_subscriber_only() -> TbResult<()> {
    let shop = ShopId::from(1);
    let subscriber = UserId::from(1);
    let owner = UserId::from(2);
    let sub = sub_row(
        SubscriptionId::from(1),
        shop,
        subscriber,
        SubscriptionStatus::Pending,
    );
    let notification = notification_row(
        owner,
        NotificationLifecycle::Persistent,
        NotificationKind::SubCancelled {
            subscription_id: SubscriptionId::from(1),
            shop_id: shop,
            shop_name: "Bike Barn".to_string(),
        },
        None,
    );

    let mut store = MockStore::new();
    // cancel(owner) reads the sub then denies; cancel(subscriber) reads it
    // again then deletes it; read(subscriber) then hits the deleted row.
    // The same `subscription_get` is called three times with three outcomes,
    // so a stateful counter drives the canned responses in call order.
    let sub_owned = sub.clone();
    let counter = std::sync::Arc::new(std::sync::Mutex::new(0));
    let counter_calls = counter.clone();
    store.expect_subscription_get().returning(move |_| {
        let n = *counter_calls.lock().unwrap();
        *counter_calls.lock().unwrap() += 1;
        match n {
            0 | 1 => Ok(sub_owned.clone()),
            _ => Err(Error::NotFound("subscription".into())),
        }
    });
    store.expect_part_get_for_shop().returning(|_| Ok(vec![]));
    store.expect_subscription_delete().returning(|_| Ok(()));
    store
        .expect_shop_get()
        .returning(move |_| Ok(shop_row(shop, owner, "Bike Barn", false)));
    store
        .expect_notification_create()
        .returning(move |recipient, lifecycle, kind, message| {
            assert_eq!(recipient, owner);
            assert_eq!(lifecycle, NotificationLifecycle::Persistent);
            assert_eq!(
                kind,
                NotificationKind::SubCancelled {
                    subscription_id: SubscriptionId::from(1),
                    shop_id: shop,
                    shop_name: "Bike Barn".to_string(),
                }
            );
            assert_eq!(message, None);
            Ok(notification.clone())
        });

    // Shop owner cannot cancel
    let denied = shop.cancel_subscription(sub.id, owner, &mut store).await;
    assert!(matches!(denied, Err(Error::Forbidden(_))));

    // Subscriber can cancel
    let summary = shop
        .cancel_subscription(sub.id, subscriber, &mut store)
        .await?;
    let notification = sole_notification(&summary);
    assert_eq!(notification.recipient, owner);
    assert_eq!(
        notification.kind,
        NotificationKind::SubCancelled {
            subscription_id: SubscriptionId::from(1),
            shop_id: shop,
            shop_name: "Bike Barn".to_string(),
        }
    );
    // The subscription cancellation names the shop, so it rides in the
    // summary and the frame reaches the shop's stream.
    assert_eq!(summary.shops.len(), 1);
    assert_eq!(summary.shops.get(&shop).unwrap().owner, owner);
    assert!(sub.id.read(subscriber, &mut store).await.is_err());
    Ok(())
}

/// A subscriber can cancel an active subscription when they have no parts in
/// the shop. Side effect: a `sub_cancelled` notification to the shop owner.
#[tokio::test]
async fn subscription_cancel_active_ok() -> TbResult<()> {
    let shop = ShopId::from(1);
    let subscriber = UserId::from(1);
    let owner = UserId::from(2);
    let sub = sub_row(
        SubscriptionId::from(1),
        shop,
        subscriber,
        SubscriptionStatus::Active,
    );
    let notification = notification_row(
        owner,
        NotificationLifecycle::Persistent,
        NotificationKind::SubCancelled {
            subscription_id: SubscriptionId::from(1),
            shop_id: shop,
            shop_name: "Bike Barn".to_string(),
        },
        None,
    );

    let mut store = MockStore::new();
    let sub_owned = sub.clone();
    store
        .expect_subscription_get()
        .returning(move |_| Ok(sub_owned.clone()));
    store.expect_part_get_for_shop().returning(|_| Ok(vec![]));
    store.expect_subscription_delete().returning(|_| Ok(()));
    store
        .expect_shop_get()
        .returning(move |_| Ok(shop_row(shop, owner, "Bike Barn", false)));
    store
        .expect_notification_create()
        .returning(move |recipient, _, kind, _| {
            assert_eq!(recipient, owner);
            assert_eq!(
                kind,
                NotificationKind::SubCancelled {
                    subscription_id: SubscriptionId::from(1),
                    shop_id: shop,
                    shop_name: "Bike Barn".to_string(),
                }
            );
            Ok(notification.clone())
        });

    let summary = shop
        .cancel_subscription(sub.id, subscriber, &mut store)
        .await?;
    let notification = sole_notification(&summary);
    assert_eq!(notification.recipient, owner);
    assert_eq!(
        notification.kind,
        NotificationKind::SubCancelled {
            subscription_id: SubscriptionId::from(1),
            shop_id: shop,
            shop_name: "Bike Barn".to_string(),
        }
    );
    Ok(())
}

/// A subscriber with parts still registered in the shop cannot cancel: a
/// conflict.
#[tokio::test]
async fn subscription_cancel_conflict_parts_in_shop() -> TbResult<()> {
    let shop = ShopId::from(1);
    let subscriber = UserId::from(1);
    let sub = sub_row(
        SubscriptionId::from(1),
        shop,
        subscriber,
        SubscriptionStatus::Active,
    );
    let bike = part_row(PartId::from(1), subscriber);

    let mut store = MockStore::new();
    let sub_owned = sub.clone();
    store
        .expect_subscription_get()
        .returning(move |_| Ok(sub_owned.clone()));
    store
        .expect_part_get_for_shop()
        .returning(move |_| Ok(vec![bike.clone()]));

    let result = shop
        .cancel_subscription(sub.id, subscriber, &mut store)
        .await;
    assert!(matches!(&result, Err(Error::Conflict(msg)) if msg.contains("parts in the shop")));
    Ok(())
}

// === queries ===

/// The shop owner sees only the pending subscriptions for their shop, each
/// with its shop details.
#[tokio::test]
async fn subscription_get_pending_for_shop() -> TbResult<()> {
    let shop = ShopId::from(1);
    let owner = UserId::from(2);
    let subscriber = UserId::from(1);
    let s2_user = UserId::from(4);
    // one active (filtered out), one pending (kept)
    let active = sub_row(
        SubscriptionId::from(1),
        shop,
        subscriber,
        SubscriptionStatus::Active,
    );
    let pending = sub_row(
        SubscriptionId::from(2),
        shop,
        s2_user,
        SubscriptionStatus::Pending,
    );

    let mut store = MockStore::new();
    store
        .expect_shop_get()
        .returning(move |_| Ok(shop_row(shop, owner, "Bike Barn", false)));
    store
        .expect_subscriptions_for_shop()
        .returning(move |_| Ok(vec![active.clone(), pending.clone()]));
    store.expect_user_get().returning(move |id| {
        Ok(User {
            id,
            name: "Rider".to_string(),
            firstname: "Test".to_string(),
            avatar: None,
            is_admin: false,
            onboarding_status: OnboardingStatus::Pending,
        })
    });

    let pending_list = ShopSubscription::get_pending_for_shop(shop, owner, &mut store).await?;
    assert_eq!(pending_list.len(), 1);
    assert_eq!(pending_list[0].user_id, s2_user);
    assert_eq!(pending_list[0].shop.name, "Bike Barn");
    Ok(())
}

/// `with_shop_details` maps each subscription to its shop details.
#[tokio::test]
async fn subscription_with_shop_details() -> TbResult<()> {
    let shop = ShopId::from(1);
    let subscriber = UserId::from(1);
    let sub = sub_row(
        SubscriptionId::from(1),
        shop,
        subscriber,
        SubscriptionStatus::Pending,
    );

    let mut store = MockStore::new();
    store
        .expect_shop_get()
        .returning(move |_| Ok(shop_row(shop, UserId::from(2), "Bike Barn", false)));
    store.expect_user_get().returning(move |id| {
        Ok(User {
            id,
            name: "Rider".to_string(),
            firstname: "Test".to_string(),
            avatar: None,
            is_admin: false,
            onboarding_status: OnboardingStatus::Pending,
        })
    });

    let details = ShopSubscription::with_shop_details(vec![sub], &mut store).await?;
    assert_eq!(details.len(), 1);
    assert_eq!(details[0].shop.id, shop);
    assert_eq!(details[0].shop.name, "Bike Barn");
    Ok(())
}

/// Read access to a shop passes for an active subscriber (not the owner).
#[tokio::test]
async fn subscription_check_active_ok() -> TbResult<()> {
    let shop = ShopId::from(1);
    let subscriber = UserId::from(1);
    let owner = UserId::from(2);
    let active = sub_row(
        SubscriptionId::from(1),
        shop,
        subscriber,
        SubscriptionStatus::Active,
    );

    let mut store = MockStore::new();
    store
        .expect_shop_get()
        .returning(move |_| Ok(shop_row(shop, owner, "Bike Barn", false)));
    store
        .expect_subscription_find_active()
        .returning(move |_, _| Ok(Some(active.clone())));

    // `check` is pub(super), exercised here via get_for_read, which calls it.
    ShopId::get_for_read(shop.into(), subscriber, &mut store).await?;
    Ok(())
}
