import { mapableState } from "./mapable.svelte";
import { Shop, shops } from "./shop.svelte";
import { send } from "./utils";
import { onNotification } from "./stream";

export type SubscriptionStatus =
  "pending" | "active" | "rejected" | "cancelled";

/// The wire shape of one subscription row from the subscription endpoints:
/// the subscription's fields plus the embedded shop.
export type ShopSubscriptionRow = {
  id: number;
  shop_id: number;
  user_id: number;
  user_name: string;
  status: SubscriptionStatus;
  created_at: string;
  updated_at: string;
  shop: Shop;
};

export class ShopSubscription {
  id?: number;
  shop_id: number;
  user_id: number;
  user_name: string;
  status: SubscriptionStatus;
  created_at: Date;
  updated_at: Date;
  shop: Shop;

  constructor(data: ShopSubscriptionRow) {
    this.id = data.id;
    this.shop_id = data.shop_id;
    this.user_id = data.user_id;
    this.user_name = data.user_name;
    this.status = data.status;
    this.created_at = new Date(data.created_at);
    this.updated_at = new Date(data.updated_at);
    this.shop = new Shop(data.shop);
  }
}

export const subscriptions = mapableState(
  "id",
  (data) => new ShopSubscription(data),
);

/// The per-user "my subscriptions" door: fetch the list, populate the
/// shared `subscriptions` collection (read by the subscriptions view and
/// the notification panel), and fold the active subscriptions' shops into
/// the shops collection (a subscribed shop stays visible). Never rejects:
/// a failed load resolves through (the seam raised the toast) and leaves
/// the collections as they are — the door owns its failure handling, so
/// fire-and-forget callers need no catch.
export async function loadSubscriptions(): Promise<void> {
  const rows = (await send("/api/shop/subscriptions", "GET")) as
    ShopSubscriptionRow[] | null;
  if (rows === null) return;
  // The collection's prepfn turns each wire row into a `ShopSubscription`.
  subscriptions.setMap(rows as unknown as ShopSubscription[]);
  shops.updateMap(rows.filter((s) => s.status === "active").map((s) => s.shop));
}

/// The shop-scoped subscription list door: fetch and return the list. The
/// owner's view holds the result in local component state — a per-shop query
/// must not force a shared collection to be torn down on every shop switch.
/// Never rejects: a failed load resolves `null` (the seam raised the
/// toast) and the caller keeps the list it shows.
export async function shopSubscriptions(
  shopId: number,
): Promise<ShopSubscription[] | null> {
  const rows = (await send(`/api/shop/${shopId}/subscriptions`, "GET")) as
    ShopSubscriptionRow[] | null;
  if (rows === null) return null;
  return rows.map((d) => new ShopSubscription(d));
}

/// The per-user collection is re-fetched, debounced, when a `sub_response`
/// notification arrives (the owner's approval or rejection, an auto-approve
/// shop's acceptance): the requester's subscriptions view and the
/// notification panel's approved/rejected text update live. The
/// notification is requester-scoped and carries no shop, so there is
/// nothing to match — every `sub_response` frame is the requester's own.
onNotification(["sub_response"], () => {
  // The door never rejects (a failed re-fetch leaves the collections as
  // they are; the seam raised the toast) — no catch needed here.
  loadSubscriptions();
});
