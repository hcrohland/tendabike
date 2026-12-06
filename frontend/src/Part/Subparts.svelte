<script lang="ts">
  import { type Position } from "../lib/types.svelte";
  import { buildAssemblyTree } from "../lib/assembly";
  import PartCard from "./PartCard.svelte";
  import { Part } from "../lib/part";
  import { Attachment } from "../lib/attachment";
  import Wizard from "./Wizard.svelte";

  interface Props {
    part: Part;
    attachees: Attachment[];
  }

  let { part, attachees }: Props = $props();

  // the slot the gear occupies: its live row's slot, else the slot of its
  // latest row (a detached anchor keeps the slot its assembly sat in — the
  // slot flows from the anchor), else the gear type's first declared slot
  // for a loose anchor with no row at all
  let gearPosition = $derived.by(
    (): Position | null =>
      part.attachments().find((a) => a.isAttached())?.position ??
      part.attachments().at(0)?.position ??
      part.type().positions[0] ??
      "single",
  );
</script>

{#if attachees.length > 0}
  <div class="flex flex-col gap-3">
    {#each buildAssemblyTree(part.type(), gearPosition, attachees) as node (node.type.id + (node.position ?? ""))}
      <PartCard {...node} />
    {/each}
  </div>
{/if}

{#if part.isGear()}
  <Wizard gear={part} {attachees} />
{/if}
