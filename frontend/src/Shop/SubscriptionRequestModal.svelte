<script module lang="ts">
  import type { Shop } from "../lib/shop.svelte";

  const modal = $state<{
    open: boolean;
    shop: Shop | undefined;
    message: string;
  }>({
    open: false,
    shop: undefined,
    message: "",
  });

  export function requestSubscription(g: Shop) {
    modal.shop = g;
    modal.message = "";
    modal.open = true;
  }
</script>

<script lang="ts">
  import { Label, Textarea } from "flowbite-svelte";
  import type { Snippet } from "svelte";
  import * as m from "../../paraglide/messages";
  import Modal from "../Widgets/Modal.svelte";
  import Buttons from "../Widgets/Buttons.svelte";
  import { handleError } from "../lib/utils";
  import { loadSubscriptions } from "../lib/subscription";

  interface Props {
    children?: Snippet;
  }

  let { children }: Props = $props();

  async function onaction() {
    if (!modal.shop?.id) return;

    try {
      await modal.shop.requestSubscription(modal.message || undefined);
      // The `sub_request` notification is recipient-scoped to the shop owner,
      // so the requester's own stream never sees it — re-fetch the per-user
      // collection so the new pending request shows without a page refresh.
      await loadSubscriptions();

      modal.open = false;
      modal.message = "";
    } catch (error) {
      handleError(error as Error);
    }
  }
</script>

<Modal size="sm" bind:open={modal.open} {onaction}>
  {#snippet header()}
    {m.shop_request_subscription()}
  {/snippet}

  <div class="space-y-4">
    <p class="text-sm tb-text-strong">
      {m.shop_request_subscription_description({
        name: modal.shop?.name ?? "",
      })}
    </p>

    <div>
      <Label for="message" class="mb-2">
        {m.shop_request_message()}
      </Label>

      <Textarea
        id="message"
        bind:value={modal.message}
        placeholder={m.shop_request_message_placeholder()}
        rows={3}
      />
    </div>
  </div>

  {#snippet footer()}
    <Buttons bind:open={modal.open} label={m.shop_send_request()} />
  {/snippet}
</Modal>

{@render children?.()}
