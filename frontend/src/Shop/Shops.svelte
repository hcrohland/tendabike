<script lang="ts">
  import * as m from "../../paraglide/messages";

  import ShopList from "./ShopList.svelte";
  import { Shop, shops } from "../lib/shop.svelte";
  import { createShop } from "./ShopModal.svelte";
  import { getUser, users } from "../lib/user.svelte";
  import { stateValues } from "../lib/mapable.svelte";
  import ShopSubscriptions from "./ShopSubscriptions.svelte";
  import NeutralButton from "../Widgets/NeutralButton.svelte";

  /// The /shops page: the owner's shops, each with its pending subscription
  /// requests, plus the create-shop action.
  let myShops = $derived(
    stateValues(shops).filter((g) => g.owner === getUser()?.id),
  );
</script>

<div class="space-y-6">
  <h3 class="mb-4 text-lg font-semibold">{m.shop_my_shops()}</h3>

  {#if myShops.length === 0}
    <div class="py-12 text-center">
      <p class="mb-4">
        {m.shop_none_owned()}
      </p>

      <NeutralButton onclick={() => createShop()}>
        {m.shop_create_first()}
      </NeutralButton>
    </div>
  {:else}
    <div>
      <ShopList shops={myShops} {users}>
        {#snippet sub(shop: Shop)}
          <ShopSubscriptions shopId={shop.id!} />
        {/snippet}
      </ShopList>
    </div>

    <NeutralButton onclick={() => createShop()}>
      {m.shop_create()}
    </NeutralButton>
  {/if}
</div>
