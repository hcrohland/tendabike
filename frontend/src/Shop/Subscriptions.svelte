<script lang="ts">
  import { Button, ButtonGroup, Dropdown, Checkbox, Li } from "flowbite-svelte";
  import { DropdownItem } from "flowbite-svelte";
  import * as m from "../../paraglide/messages";
  import { myfetch } from "../lib/utils";
  import { Shop, shops } from "../lib/shop.svelte";
  import ShopSearch from "./ShopSearch.svelte";
  import type { ShopSubscription } from "../lib/subscription";
  import {
    subscriptions as subscriptionsMap,
    loadSubscriptions,
  } from "../lib/subscription";
  import SubscriptionCard from "./SubscriptionCard.svelte";
  import { requestSubscription } from "./SubscriptionRequestModal.svelte";
  import { allGear, Part, parts } from "../lib/part";
  import { stateValues } from "../lib/mapable.svelte";
  import { getCategory } from "../lib/types.svelte";
  import NeutralButton from "../Widgets/NeutralButton.svelte";

  interface Props {
    shopid?: number;
  }

  // coming from the subscription link
  let { shopid }: Props = $props();

  /// The per-user "my subscriptions": the shared collection the door
  /// populates (the notification panel reads the same source). Stream
  /// refreshes keep the view live without blanking it (user story 15).
  let subscriptions = $derived(stateValues(subscriptionsMap));
  let loading = $state(true);
  let confirmingAction = $state<{
    id: number;
    action: "unsubscribe" | "delete";
  } | null>(null);

  function startConfirmation(
    subscriptionId: number,
    action: "unsubscribe" | "delete",
  ) {
    confirmingAction = { id: subscriptionId, action };
  }

  function cancelConfirmation() {
    confirmingAction = null;
  }

  async function cancelSubscription(subscription: ShopSubscription) {
    await myfetch(`/api/shop/subscriptions/${subscription.id}`, "DELETE").then(
      () => shops.deleteItem(subscription.shop_id),
    );
    confirmingAction = null;
    await loadSubscriptions();
  }

  /// the registration link sets the shopid
  /// to trigger an automatic subscription dialog
  async function register() {
    if (shopid) {
      // Fire-and-forget: the seam raises the toast on failure; the swallow
      // keeps the rejection from surfacing as an unhandled rejection.
      myfetch(`/api/shop/` + shopid)
        .then((s) => new Shop(s))
        .then((shop) => requestSubscription(shop))
        .catch(() => undefined);
      shopid = undefined;
    }
  }

  let mygear = $derived(allGear(getCategory()!));

  // An ordinary awaited call: a failed gear registration surfaces as the
  // seam's toast (user story 5).
  async function registerGear(part: Part, shopid: number, checked: boolean) {
    if (checked) await Shop.registerPart(part, shopid);
    else await Shop.unregisterPart(part);
  }

  $effect(() => {
    // The door owns the load: it populates the shared collection (and folds
    // the active subscriptions' shops into the shops collection). The
    // `sub_response` re-fetch is the door's (module-scoped), so this view
    // only needs the initial load. Fire-and-forget: the seam raises the
    // toast on failure; the swallow keeps the rejection from surfacing as
    // an unhandled rejection.
    loadSubscriptions()
      .catch(() => undefined)
      .finally(() => (loading = false));

    register();
  });
</script>

<div class="space-y-6">
  <div>
    <h3 class="mb-4 text-lg font-semibold">
      {m.shop_my_subscriptions()}
    </h3>

    {#if loading}
      <p>{m.loading()}</p>
    {:else if subscriptions.length === 0}
      <p>
        {m.shop_no_subscriptions()}
      </p>
    {:else}
      <div class="flex flex-col gap-1 sm:gap-2">
        {#each subscriptions as subscription (subscription.id)}
          {@const hasParts = stateValues(parts).some(
            (p) => p.shop == subscription.shop_id,
          )}
          {#snippet menu()}
            {#if subscription.status === "pending"}
              <DropdownItem onclick={() => cancelSubscription(subscription)}>
                {m.action_cancel()}
              </DropdownItem>
            {:else if subscription.status === "active"}
              <DropdownItem>
                {m.shop_register_gear({ category: getCategory()!.name })}
              </DropdownItem>

              <Dropdown simple>
                {#each mygear as gear}
                  <Li class="m-3">
                    <Checkbox
                      checked={gear.shop == subscription.shop_id}
                      onchange={(e) =>
                        registerGear(
                          gear,
                          subscription.shop_id,
                          (e.target as HTMLInputElement).checked,
                        )}
                    >
                      {gear.name}
                    </Checkbox>
                  </Li>
                {/each}
              </Dropdown>

              <DropdownItem
                disabled={hasParts}
                title={hasParts ? m.shop_unsubscribe_disabled() : undefined}
                onclick={() =>
                  startConfirmation(subscription.id!, "unsubscribe")}
              >
                {m.shop_unsubscribe()}
              </DropdownItem>
            {/if}
          {/snippet}

          {#snippet body()}
            <div class="flex flex-col gap-2 min-w-48">
              <p class="text-sm">
                {confirmingAction!.action === "unsubscribe"
                  ? m.shop_confirm_unsubscribe()
                  : m.shop_confirm_delete_request()}
              </p>

              <div class="flex gap-2">
                <Button
                  size="xs"
                  color="red"
                  onclick={() => cancelSubscription(subscription)}
                >
                  {m.action_confirm()}
                </Button>

                <NeutralButton size="xs" onclick={cancelConfirmation}>
                  {m.action_cancel()}
                </NeutralButton>
              </div>
            </div>
          {/snippet}

          <SubscriptionCard
            {subscription}
            menu={subscription.status === "pending" ||
            subscription.status === "active"
              ? menu
              : undefined}
            statusAction={subscription.status === "rejected"
              ? () => startConfirmation(subscription.id!, "delete")
              : undefined}
            body={confirmingAction?.id === subscription.id ? body : undefined}
          />
        {/each}
      </div>
    {/if}
  </div>
</div>

<ShopSearch {subscriptions} />
