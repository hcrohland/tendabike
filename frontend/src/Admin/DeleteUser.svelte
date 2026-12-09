<script lang="ts">
  import { myfetch } from "../lib/utils";
  import type { User } from "../lib/user.svelte";
  import Buttons from "../Widgets/Buttons.svelte";
  import Modal from "../Widgets/Modal.svelte";
  import * as m from "../../paraglide/messages";

  let user = $state<any>();

  let { refresh } = $props();
  let open = $state(false);

  async function onaction() {
    // Fire-and-forget: the seam raises the toast on failure; the swallow
    // keeps the rejection from surfacing as an unhandled rejection.
    myfetch("/admin/delete/" + user.id, "DELETE")
      .then(refresh)
      .catch(() => undefined);
    open = false;
  }

  export const start = (p: User) => {
    user = p;
    open = true;
    refresh = refresh;
  };
</script>

<Modal size="xs" bind:open {onaction}>
  {#snippet header()}
    {m.admin_delete_user_confirm({ name: `${user.firstname} ${user.name}` })}
  {/snippet}
  {#snippet footer()}
    <Buttons bind:open label={m.action_delete()} />
  {/snippet}
</Modal>
