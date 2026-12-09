<script lang="ts">
  import {
    DropdownDivider,
    DropdownItem,
    Label,
    Select,
  } from "flowbite-svelte";
  import * as m from "../../paraglide/messages";
  import { Shop, getShop, shops } from "../lib/shop.svelte";
  import { getUser } from "../lib/user.svelte";
  import { stateValues } from "../lib/mapable.svelte";
  import type { Part } from "../lib/part";
  import type { Attachment } from "../lib/attachment";

  interface Props {
    part: Part;
    last_attachment?: Attachment;
  }

  let { part, last_attachment }: Props = $props();

  let disabled = $derived(
    last_attachment && last_attachment.isAttached() && !part.isGear(),
  );

  // Fetch user's shops (only owned shops, not in shop mode)
  let userShops = $derived(getShop() ? [] : stateValues(shops));

  // Ordinary awaited calls: a failed registration or unregistration surfaces
  // as the seam's toast (user stories 4 and 5) instead of nothing happening.
  async function unregisterFromShop() {
    await Shop.unregisterPart(part);
  }

  // Toggle registration of this part to a shop
  async function registerToShop(shopid: number) {
    await Shop.registerPart(part, shopid);
  }
</script>

{#if part.shop || !disabled}
  {#if part.shop && !disabled}
    <DropdownDivider />
    <DropdownItem onclick={unregisterFromShop}>
      {m.shop_unregister_from({ name: shops[part.shop]?.name ?? "" })}
    </DropdownItem>
  {:else if !getShop() && getUser()?.id === part.owner && userShops.length > 0}
    <DropdownDivider />
    <DropdownItem class="flex items-center gap-2">
      <Label>
        {m.shop_register_to()}
        <Select
          onchange={(e: any) => registerToShop(e.target.value)}
          {disabled}
          placeholder={m.shop_choose_placeholder()}
        >
          {#each userShops as shop}
            <option value={shop.id}>
              {shop.name}
            </option>
          {/each}
        </Select>
      </Label>
    </DropdownItem>
  {/if}
{/if}
