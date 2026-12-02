<script module lang="ts">
  import { Part } from "../lib/part";
  import type { Position } from "../lib/types.svelte";

  const modal = $state<{
    open: boolean;
    part: Part | undefined;
    time: Date;
    gear: number | undefined;
    hook: number | undefined;
    position: Position | undefined;
  }>({
    open: false,
    part: undefined,
    time: new Date(),
    gear: undefined,
    hook: undefined,
    position: undefined,
  });

  export const attachPart = (p: Part) => {
    modal.part = p;
    modal.time = new Date();
    modal.gear = undefined;
    modal.hook = undefined;
    modal.position = undefined;
    modal.open = true;
  };
</script>

<script lang="ts">
  import { types } from "../lib/types.svelte";
  import AttachForm from "./AttachForm.svelte";
  import Buttons from "../Widgets/Buttons.svelte";
  import Modal from "../Widgets/Modal.svelte";
  import { m } from "../../paraglide/messages";

  async function onaction() {
    await modal.part!.attach(
      modal.time!,
      true,
      modal.gear!,
      modal.hook!,
      modal.position,
    );
    modal.open = false;
  }
</script>

{#if modal.part}
  <Modal bind:open={modal.open} {onaction}>
    {#snippet header()}
      {m.attachpart_header({
        type: types[modal.part!.what].localizedName(),
        name: modal.part!.name,
        vendor: modal.part!.vendor,
        model: modal.part!.model,
      })}
    {/snippet}
    <AttachForm
      bind:time={modal.time}
      bind:gear={modal.gear}
      bind:hook={modal.hook}
      bind:position={modal.position}
      part={modal.part}
    />

    {#snippet footer()}
      <Buttons bind:open={modal.open} label={m.action_attach()} />
    {/snippet}
  </Modal>
{/if}
