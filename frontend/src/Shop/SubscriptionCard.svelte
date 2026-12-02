<script lang="ts">
  import Card from "../Widgets/Card.svelte";
  import Chip from "../Widgets/Chip.svelte";
  import Menu from "../Widgets/Menu.svelte";
  import NeutralButton from "../Widgets/NeutralButton.svelte";
  import type { Snippet } from "svelte";
  import * as m from "../../paraglide/messages";
  import type {
    ShopSubscription,
    SubscriptionStatus,
  } from "../lib/subscription";
  import { shops, enterShop } from "../lib/shop.svelte";

  interface Props {
    subscription: ShopSubscription;
    menu?: Snippet;
    body?: Snippet;
    /// When set, the status label renders as an actionable button (labelled
    /// with the status) running this handler, in place of the status chip and
    /// the three-dot menu.
    statusAction?: () => void;
  }

  let { subscription, menu, body, statusAction }: Props = $props();

  let name = $derived(
    subscription.shop ? subscription.shop.name : shops[subscription.id!].name,
  );

  function statusLabel(status: SubscriptionStatus): string {
    switch (status) {
      case "active":
        return m.subscription_status_active();
      case "rejected":
        return m.subscription_status_rejected();
      case "pending":
        return m.subscription_status_pending();
      case "cancelled":
        return m.subscription_status_cancelled();
      default: {
        const _exhaustive: never = status;
        return _exhaustive;
      }
    }
  }
</script>

<Card color="secondary">
  <div class="flex items-center justify-between gap-1 sm:gap-2 p-1">
    <span class="font-medium text-sm min-w-0 truncate">{name}</span>
    <div class="flex items-center gap-1 sm:gap-2 shrink-0">
      {#if subscription.status !== "active"}
        {#if statusAction}
          <NeutralButton size="xs" onclick={statusAction}>
            {statusLabel(subscription.status)}
          </NeutralButton>
        {:else}
          <Chip value={statusLabel(subscription.status)} label="" />
        {/if}
      {/if}
      <span class="text-xs">
        {new Date(subscription.created_at).toLocaleDateString()}
      </span>
      {#if subscription.status === "active"}
        <NeutralButton onclick={() => enterShop(subscription.shop)}>
          {m.shop_enter_named({ name: subscription.shop.name })}
        </NeutralButton>
      {/if}
      {#if menu}
        <Menu>
          {@render menu()}
        </Menu>
      {/if}
    </div>
  </div>
  {#if subscription.user_name}
    <div class="px-1 pb-1 text-xs tb-text-muted">
      {m.shop_by()}
      {subscription.user_name}
    </div>
  {/if}
  {#if body}
    <div class="p-1 sm:p-2">
      {@render body()}
    </div>
  {/if}
</Card>
