<script lang="ts">
  let categories: number[] = [];

  let promise: any;
  function ontoggle(e: any) {
    if (e.newState == "open") {
      promise = myfetch("/api/part/categories").then(
        (data) => (categories = data),
      );
    }
  }

  import { myfetch } from "../lib/utils";
  import { Dropdown, DropdownItem, Spinner } from "flowbite-svelte";
  import { setCategory, types } from "../lib/types.svelte";
  import { ChevronDownOutline } from "flowbite-svelte-icons";
  import { m } from "../../paraglide/messages";
</script>

<DropdownItem class="cursor-pointer">
  {m.sport_switch()}
  <ChevronDownOutline class="inline" />
</DropdownItem>
<Dropdown simple {ontoggle}>
  {#await promise}
    <DropdownItem>
      <Spinner />
    </DropdownItem>
  {:then}
    {#each categories.sort() as cat}
      <DropdownItem onclick={() => setCategory(types[cat])}>
        {types[cat].localizedName()}
      </DropdownItem>
    {/each}
  {:catch}
    <!-- The fetch seam raised the toast; nothing else to render. -->
  {/await}
</Dropdown>
