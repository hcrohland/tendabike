<script lang="ts">
  import { types, Type } from "../lib/types.svelte";
  import { filterValues, by } from "../lib/mapable.svelte";
  import PartCard from "./PartCard.svelte";
  import { Part } from "../lib/part";
  import { Attachment } from "../lib/attachment";
  import Wizard from "./Wizard.svelte";

  interface Props {
    part: Part;
    attachees: Attachment[];
  }

  let { part, attachees }: Props = $props();

  type TreeNode = {
    attachments: Attachment[];
    type: Type;
    position?: string;
    children: TreeNode[];
  };

  function buildTree(hook: Type, attachees: Attachment[]): TreeNode[] {
    const typeList = filterValues(types, (a: Type) =>
      a.hooks.includes(hook.id),
    ).sort((a: Type, b: Type) => a.order - b.order);

    const nodes: TreeNode[] = [];
    for (const type of typeList) {
      const all = attachees.filter(
        (a: Attachment) => a.hook == hook.id && a.what == type.id,
      );
      if (type.positions.length > 0) {
        for (const pos of type.positions) {
          const attachments = all.filter((a) => a.position == pos);
          if (attachments.length > 0) {
            attachments.sort(by("attached"));
            const childAttachees = attachees.filter((a) => a.position == pos);
            nodes.push({
              attachments,
              type,
              position: pos,
              children: buildTree(type, childAttachees),
            });
          }
        }
      } else {
        if (all.length > 0) {
          all.sort(by("attached"));
          nodes.push({
            attachments: all,
            type,
            children: buildTree(type, attachees),
          });
        }
      }
    }
    return nodes;
  }
</script>

{#if attachees.length > 0}
  <div class="flex flex-col gap-3">
    {#each buildTree(part.type(), attachees) as node (node.type.id + (node.position ?? ""))}
      <PartCard {...node} />
    {/each}
  </div>
{/if}

{#if part.isGear()}
  <Wizard gear={part} {attachees} />
{/if}
