<script lang="ts">
  import { Button, Input } from "flowbite-svelte";
  import { DropdownItem } from "flowbite-svelte";
  import * as m from "../../paraglide/messages";
  import { myfetch, handleError } from "../lib/utils";
  import type { ShopSubscription } from "../lib/subscription";
  import { shopSubscriptions } from "../lib/subscription";
  import { shops } from "../lib/shop.svelte";
  import { frameTouchesShop, onNotification } from "../lib/stream";
  import SubscriptionCard from "./SubscriptionCard.svelte";
  import NeutralButton from "../Widgets/NeutralButton.svelte";

  interface Props {
    shopId: number;
  }

  let { shopId }: Props = $props();

  /// The shop-scoped subscription list: local component state the door
  /// refills (a per-shop query must not force a shared collection to be
  /// torn down on every shop switch). Stream refreshes keep the list live
  /// without blanking it (user story 15).
  let subscriptions = $state<ShopSubscription[]>([]);
  let loading = $state(true);
  let respondingTo = $state<number | null>(null);
  let responseMessage = $state("");

  async function loadSubscriptions() {
    try {
      subscriptions = await shopSubscriptions(shopId);
    } catch (error) {
      handleError(error as Error);
    }
  }

  async function approveSubscription(subscriptionId: number, message?: string) {
    try {
      await myfetch(
        `/api/shop/subscriptions/${subscriptionId}/approve`,
        "POST",
        {
          message: message || null,
        },
      );
      respondingTo = null;
      responseMessage = "";
      await loadSubscriptions();
    } catch (error) {
      handleError(error as Error);
    }
  }

  async function rejectSubscription(subscriptionId: number, message?: string) {
    try {
      await myfetch(
        `/api/shop/subscriptions/${subscriptionId}/reject`,
        "POST",
        {
          message: message || null,
        },
      );
      respondingTo = null;
      responseMessage = "";
      await loadSubscriptions();
    } catch (error) {
      handleError(error as Error);
    }
  }

  function startResponding(subscriptionId: number) {
    respondingTo = subscriptionId;
    responseMessage = "";
  }

  function cancelResponding() {
    respondingTo = null;
    responseMessage = "";
  }

  $effect(() => {
    loadSubscriptions().finally(() => (loading = false));
    // The list re-fetches, debounced, on a subscription notification — and
    // only when the frame's shop is the shop this view shows (the owner's
    // tabs on other shops stay quiet, user story 8). Each refresh is a full
    // list re-fetch: the frame carries the notification, not the row.
    return onNotification(["sub_request", "sub_cancelled"], (frame) => {
      if (frameTouchesShop(frame, shopId)) loadSubscriptions();
    });
  });
</script>

<div class="space-y-6">
  {#if !(shops[shopId].auto_approve && subscriptions.length === 0)}
    <div>
      <div class="mb-4 flex items-center justify-between">
        <h3 class="text-lg font-semibold">
          {m.shop_pending_requests()}
        </h3>

        <NeutralButton size="sm" onclick={loadSubscriptions}>
          {m.header_refresh()}
        </NeutralButton>
      </div>

      {#if loading}
        <p>{m.loading()}</p>
      {:else if subscriptions.length === 0}
        <p>
          {m.shop_no_pending_requests()}
        </p>
      {:else}
        <div class="flex flex-col gap-1 sm:gap-2">
          {#each subscriptions as subscription (subscription.id)}
            {#snippet menu()}
              {#if subscription.status === "pending"}
                <DropdownItem onclick={() => startResponding(subscription.id!)}>
                  {m.action_respond()}
                </DropdownItem>
              {/if}
            {/snippet}

            {#snippet body()}
              <div class="flex min-w-48 flex-col gap-2">
                <Input
                  type="text"
                  bind:value={responseMessage}
                  placeholder={m.shop_response_placeholder()}
                  size="sm"
                />
                <div class="flex gap-2">
                  <Button
                    size="xs"
                    color="green"
                    onclick={() =>
                      approveSubscription(subscription.id!, responseMessage)}
                  >
                    {m.action_approve()}
                  </Button>
                  <Button
                    size="xs"
                    color="red"
                    onclick={() =>
                      rejectSubscription(subscription.id!, responseMessage)}
                  >
                    {m.action_reject()}
                  </Button>
                  <NeutralButton size="xs" onclick={cancelResponding}>
                    {m.action_cancel()}
                  </NeutralButton>
                </div>
              </div>
            {/snippet}

            <SubscriptionCard
              {subscription}
              menu={subscription.status === "pending" ? menu : undefined}
              body={respondingTo === subscription.id ? body : undefined}
            />
          {/each}
        </div>
      {/if}
    </div>
  {/if}
</div>
