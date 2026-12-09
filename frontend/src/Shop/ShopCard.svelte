<script lang="ts">
  import Card from "../Widgets/Card.svelte";
  import Chip from "../Widgets/Chip.svelte";
  import Menu from "../Widgets/Menu.svelte";
  import NeutralButton from "../Widgets/NeutralButton.svelte";
  import type { Snippet } from "svelte";
  import * as m from "../../paraglide/messages";

  import { Shop, enterShop } from "../lib/shop.svelte";
  import { type UserPublic } from "../lib/user.svelte";
  import { type Map } from "../lib/mapable.svelte";
  import { frameTouchesShop, onNotification } from "../lib/stream";

  interface Props {
    shop: Shop;
    users: Map<UserPublic>;
    isOwner?: boolean;
    sub?: Snippet<[Shop]>;
    children?: Snippet;
  }

  let { sub, shop, users, isOwner = false, children }: Props = $props();

  let owner = $derived(users[shop.owner]);

  let partsCount = $state(0);

  async function loadPartsCount() {
    if (shop.id && isOwner) {
      // An ordinary awaited call: a failed refresh surfaces as the seam's
      // toast (user story 6) instead of vanishing into the console.
      const parts = await shop.getParts();
      partsCount = parts.length;
    }
  }

  $effect(() => {
    loadPartsCount();
    // The parts count re-fetches, debounced, on a part notification — and
    // only when the frame's shop is the shop this card shows (user story 8).
    // Each refresh is a full re-fetch: the frame carries the notification,
    // not the part.
    return onNotification(["part_registered", "part_unregistered"], (frame) => {
      if (frameTouchesShop(frame, shop.id)) loadPartsCount();
    });
  });
</script>

<Card color="secondary">
  <!-- Header: name + per-entity action (owner menu, non-owner request button) -->
  <div class="flex items-center justify-between gap-1 sm:gap-2">
    <span class="font-bold text-base sm:text-lg wrap-break-word min-w-0">
      {shop.name}
    </span>
    <div class="flex items-center gap-1 sm:gap-2 shrink-0">
      {#if isOwner}
        <NeutralButton onclick={() => enterShop(shop)}>
          {m.shop_enter_named({ name: shop.name })}
        </NeutralButton>
      {/if}
      {#if children}
        {#if isOwner}
          <Menu>
            {@render children?.()}
          </Menu>
        {:else}
          {@render children?.()}
        {/if}
      {/if}
    </div>
  </div>

  {#if !isOwner && owner.firstname && owner.name}
    <div class="mt-1 text-sm">
      {m.shop_by()}
      {owner.firstname}
      {owner.name}
    </div>
  {/if}

  {#if shop.description}
    <div class="mt-1 text-sm">
      {shop.description}
    </div>
  {/if}

  {#if isOwner}
    <div class="mt-2 flex items-center gap-1 sm:gap-2">
      <Chip
        value={String(partsCount)}
        label={partsCount === 1 ? m.shop_part() : m.shop_parts()}
      />
      <Chip value={m.shop_owner()} label="" />
    </div>
  {/if}

  <div class="mt-2 text-xs">
    {m.shop_created()}
    {new Date(shop.created_at).toLocaleDateString()}
  </div>

  {#if sub}
    <div class="mt-2">
      {@render sub(shop)}
    </div>
  {/if}
</Card>
