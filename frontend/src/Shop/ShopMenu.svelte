<script lang="ts">
  import { Dropdown, DropdownDivider, DropdownItem } from "flowbite-svelte";
  import { ChevronDownOutline } from "flowbite-svelte-icons";
  import * as m from "../../paraglide/messages";

  import { Shop, shops, getShop, enterShop } from "../lib/shop.svelte";
  import { subscriptions } from "../lib/subscription";
  import { getUser } from "../lib/user.svelte";
  import { stateValues } from "../lib/mapable.svelte";

  let myshops = $derived(stateValues(shops));

  /// The owned-shops count: part of the user's Summary, so it is available
  /// immediately and the label is reliable.
  let owned = $derived(myshops.filter((g) => g.owner === getUser()?.id));

  /// The subscription count: non-Summary data (ADR-0020), populated when the
  /// subscriptions page is visited or a subscription notification arrives —
  /// the entry reads "Find a shop" until then.
  let subscriptionCount = $derived(stateValues(subscriptions).length);
</script>

{#if !getShop()}
  <DropdownDivider />

  {#if myshops.length == 1}
    <DropdownItem onclick={() => enterShop(myshops[0])}>
      {m.shop_enter_named({ name: myshops[0].name })}
    </DropdownItem>
  {:else if myshops.length > 1}
    <DropdownItem class="cursor-pointer flex-end">
      {m.shop_enter()}
      <ChevronDownOutline class="inline" />
    </DropdownItem>

    <Dropdown simple>
      {#each myshops as shop}
        <DropdownItem onclick={() => enterShop(shop)}>
          {shop.name}
        </DropdownItem>
      {/each}
    </Dropdown>
  {/if}

  <DropdownItem href="/subscriptions">
    {subscriptionCount > 0 ? m.shop_my_subscriptions() : m.shop_find()}
  </DropdownItem>

  <DropdownItem href="/shops">
    {owned.length > 0 ? m.shop_my_shops() : m.shop_create()}
  </DropdownItem>
{/if}
