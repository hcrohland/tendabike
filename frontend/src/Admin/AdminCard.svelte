<script lang="ts">
  import { DropdownItem, Spinner } from "flowbite-svelte";
  import Card from "../Widgets/Card.svelte";
  import Chip from "../Widgets/Chip.svelte";
  import Menu from "../Widgets/Menu.svelte";
  import ProviderMark from "../Widgets/ProviderMark.svelte";
  import { providerMeta } from "../lib/provider.svelte";
  import { myfetch, send } from "../lib/utils";
  import type { AdminRow, User } from "../lib/user.svelte";
  import * as m from "../../paraglide/messages";

  let {
    row,
    refresh,
    createSync,
    deleteUser,
  }: {
    row: AdminRow;
    refresh: () => void;
    createSync: (user: User) => void;
    deleteUser: (user: User) => void;
  } = $props();

  let { user, parts, activities, events, disabled, provider } = $derived(row);

  let processing = $state(false);

  let role = $derived(
    disabled
      ? m.admin_role_disabled()
      : user.is_admin
        ? m.header_admin()
        : m.admin_role_user(),
  );

  async function processQueue() {
    processing = true;
    // the backend triggers the processing of the user's event queue; the
    // request is the trigger alone — the drain runs server-side and the
    // drained events arrive over the stream, so the client just awaits the
    // trigger's answer. A failed trigger resolves null after the seam
    // raised the toast: the card's own flow keeps running, so the spinner
    // never sticks.
    await send("/admin/process/" + user.id);
    refresh();
    processing = false;
  }

  async function disable() {
    await myfetch("/admin/disable/" + user.id, "POST");
    refresh();
  }
</script>

<Card color="secondary">
  <!-- Header row: name · role · menu -->
  <div class="flex items-center justify-between gap-1 sm:gap-2">
    <div class="flex items-center gap-1 sm:gap-2 p-1 sm:p-2 min-w-0">
      <span class="font-medium text-sm whitespace-nowrap">
        {user.firstname}
        {user.name}
      </span>
      <a
        href={"/source/users/" + user.id}
        title={providerMeta[provider].name}
        class="inline-flex items-center shrink-0"
        target="_blank"
      >
        <ProviderMark {provider} size="sm" />
      </a>
      <span class="text-xs shrink-0">
        {role}
      </span>
    </div>
    <div class="flex items-center gap-1 sm:gap-2 shrink-0">
      {#if processing}
        <Spinner size="16" />
      {:else}
        <Menu>
          {#if !disabled}
            <DropdownItem onclick={() => createSync(user)}>
              {m.admin_add_sync_event()}
            </DropdownItem>
            <DropdownItem onclick={processQueue}>
              {m.sync_process_queue()}
            </DropdownItem>
            <DropdownItem onclick={disable}>
              {m.admin_disable_user()}
            </DropdownItem>
          {/if}
          <DropdownItem onclick={() => deleteUser(user)}>
            {m.admin_delete_user()}
          </DropdownItem>
        </Menu>
      {/if}
    </div>
  </div>

  <!-- Counts -->
  <div class="flex flex-wrap items-center gap-1 sm:gap-2">
    <Chip value={String(parts)} label={m.nav_parts()} />
    <Chip value={String(activities)} label={m.nav_activities()} />
    <Chip value={String(events)} label={m.admin_col_events()} />
  </div>
</Card>
