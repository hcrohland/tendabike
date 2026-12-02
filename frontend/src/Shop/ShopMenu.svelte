<script lang="ts">
  import { DropdownDivider, DropdownItem } from "flowbite-svelte";
  import * as m from "../../paraglide/messages";

  import { getShop, ownedShops } from "../lib/shop.svelte";
  import { subscriptions } from "../lib/subscription";
  import { stateValues } from "../lib/mapable.svelte";

  /// The owned-shops count: part of the user's Summary, so it is available
  /// immediately and the label is reliable.
  let owned = $derived(ownedShops());

  /// The subscription count: non-Summary data (ADR-0020), populated when the
  /// subscriptions page is visited or a subscription notification arrives —
  /// the entry reads "Find a shop" until then.
  let subscriptionCount = $derived(stateValues(subscriptions).length);
</script>

{#if !getShop()}
  <DropdownDivider />

  <DropdownItem href="/subscriptions">
    {subscriptionCount > 0 ? m.shop_my_subscriptions() : m.shop_find()}
  </DropdownItem>

  <DropdownItem href="/shops">
    {owned.length > 0 ? m.shop_my_shops() : m.shop_create()}
  </DropdownItem>
{/if}
