<script lang="ts">
  import { send } from "../lib/utils";
  import type { User } from "../lib/user.svelte";
  import Buttons from "../Widgets/Buttons.svelte";
  import Modal from "../Widgets/Modal.svelte";
  import * as m from "../../paraglide/messages";

  let user = $state<any>();

  let { refresh } = $props();
  let open = $state(false);

  async function onaction() {
    open = false;
    // Fire-and-forget acknowledgment: `send` never rejects — on failure the
    // seam raised the toast and resolved null, so the list refresh runs only
    // after a successful delete (the endpoint answers with a JSON body).
    const deleted = await send("/admin/delete/" + user.id, "DELETE");
    if (deleted) refresh();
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
