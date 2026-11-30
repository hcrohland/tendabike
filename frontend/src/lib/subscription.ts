import { mapableState } from "./mapable.svelte";
import { Shop, shops } from "./shop.svelte";
import { myfetch, handleError } from "./utils";
import { onNotification } from "./stream";
import type { UserPublic } from "./user.svelte";

export type SubscriptionStatus =
  "pending" | "active" | "rejected" | "cancelled";

export class ShopSubscription {
  id?: number;
  shop_id: number;
  user_id: number;
  status: SubscriptionStatus;
  created_at: Date;
  updated_at: Date;
  shop: Shop;
  owner: UserPublic;

  constructor(data: any) {
    this.id = data.id;
    this.shop_id = data.shop_id;
    this.user_id = data.user_id;
    this.status = data.status;
    this.created_at = new Date(data.created_at);
    this.updated_at = new Date(data.updated_at);
    this.shop = new Shop(data.shop);
    this.owner = data.owner;
  }
}

export const subscriptions = mapableState(
  "id",
  (data) => new ShopSubscription(data),
);

/// The per-user "my subscriptions" door: fetch the list, populate the
/// shared `subscriptions` collection (read by the subscriptions view and
/// the notification panel), and fold the active subscriptions' shops into
/// the shops collection (a subscribed shop stays visible).
export async function loadSubscriptions(): Promise<void> {
  const data = (await myfetch("/api/shop/subscriptions", "GET")) ?? [];
  subscriptions.setMap(data);
  shops.updateMap(
    data.filter((s: any) => s.status === "active").map((s: any) => s.shop),
  );
}

/// The shop-scoped subscription list door: fetch and return the list. The
/// owner's view holds the result in local component state — a per-shop query
/// must not force a shared collection to be torn down on every shop switch.
export async function shopSubscriptions(
  shopId: number,
): Promise<ShopSubscription[]> {
  const data =
    (await myfetch(`/api/shop/${shopId}/subscriptions`, "GET")) ?? [];
  return data.map((d: any) => new ShopSubscription(d));
}

/// The per-user collection is re-fetched, debounced, when a `sub_response`
/// notification arrives (the owner's approval or rejection, an auto-approve
/// shop's acceptance): the requester's subscriptions view and the
/// notification panel's approved/rejected text update live. The
/// notification is requester-scoped and carries no shop, so there is
/// nothing to match — every `sub_response` frame is the requester's own.
onNotification(["sub_response"], () => {
  loadSubscriptions().catch(handleError);
});
