<script lang="ts">
  import { ButtonGroup, InputAddon } from "flowbite-svelte";
  import { myfetch } from "../lib/utils";
  import type { User } from "../lib/user.svelte";
  import DateTime from "../Widgets/DateTime.svelte";
  import Buttons from "../Widgets/Buttons.svelte";
  import { by, stateValues } from "../lib/mapable.svelte";
  import { activities } from "../lib/activity";
  import Modal from "../Widgets/Modal.svelte";
  import * as m from "../../paraglide/messages";

  let { refresh }: { refresh: () => void } = $props();
  let user: User | undefined = $state(undefined);
  let date = $state(new Date());
  let open = $state(false);
  let userParam = $state("");

  async function onaction() {
    // A failed write rejects here (the seam raised the toast): the modal
    // stays open with the form intact, so the admin can retry or cancel
    // without redoing the form.
    await myfetch(
      "/admin/sync?time=" + (date.getTime() / 1000).toFixed(0) + userParam,
    );
    open = false;
    refresh();
  }

  export const start = (u?: User) => {
    user = u;
    if (u) {
      userParam = "&user_id=" + u.id;
    } else {
      userParam = "";
    }
    open = true;
  };

  function prevdate(date: Date) {
    let prev = stateValues(activities)
      .filter((a) => a.user_id == user?.id && a.start < date)
      .sort(by("start"))[0];
    return prev ? prev.start : date;
  }
</script>

<Modal bind:open {onaction}>
  {#snippet header()}
    {#if user}
      {m.sync_create_header_named({
        name: `${user.firstname} ${user.name}`,
        id: user.id,
      })}
    {:else}
      {m.sync_create_header_all()}
    {/if}
  {/snippet}
  <ButtonGroup>
    <InputAddon>{m.sync_start_label()}</InputAddon>
    <DateTime bind:date prevdate={user ? prevdate : undefined} />
  </ButtonGroup>

  {#snippet footer()}
    <Buttons bind:open label={m.header_sync()} />
  {/snippet}
</Modal>
