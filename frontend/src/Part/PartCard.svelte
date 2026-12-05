<script lang="ts">
  import { DropdownItem } from "flowbite-svelte";
  import Card from "../Widgets/Card.svelte";
  import type { Color } from "../Widgets/color.js";
  import Menu from "../Widgets/Menu.svelte";
  import ShowMore from "../Widgets/ShowMore.svelte";
  import UsageChips from "../Usage/UsageChips.svelte";
  import type { Attachment } from "../lib/attachment";
  import type { TreeNode } from "../lib/assembly";
  import { parts } from "../lib/part";
  import { Type } from "../lib/types.svelte";
  import { usages } from "../lib/usage";
  import { plansForPart, duesForPlans } from "../lib/serviceplan";
  import PartLink from "./PartLink.svelte";
  import { newService } from "../Service/ServiceActions.svelte";
  import { attachPart } from "../Attachment/AttachPart.svelte";
  import { replacePart } from "../Attachment/ReplacePart.svelte";
  import XsButton from "../Widgets/XsButton.svelte";
  import ServiceBadge from "../Widgets/ServiceBadge.svelte";
  import PartCard from "./PartCard.svelte";
  import * as m from "../../paraglide/messages";

  let {
    attachments = $bindable([]),
    type,
    children = $bindable([]),
    color = "secondary",
  }: {
    attachments: Attachment[];
    type: Type;
    children: TreeNode[];
    color?: Color;
  } = $props();

  // Nested blocks (history entries, child cards) contrast the card: they take
  // the opposite color's surface.
  let oppositeColor: Color = $derived(
    color === "primary" ? "secondary" : "primary",
  );
  let show_more = $state(false);

  let { list, att, part, due_list } = $derived.by(() => {
    const list = attachments.map((a) => ({ att: a, part: parts[a.part_id] }));
    const att = list[0]?.att;
    const part = list[0]?.part;
    const due_list = duesForPlans(part, plansForPart(part?.id));
    return { list, att, part, due_list };
  });
</script>

{#if att}
  <!-- PartCard responsive spacing: mobile (default) uses compact padding, sm: breakpoint applies larger spacing -->
  <!-- Pattern: p-1→p-2, p-2→p-3, gap-1→gap-2, gap-2→gap-3 across all sections -->
  <Card {color} class="relative">
    <!-- Header row: type · name · menu -->
    <div class="flex items-center justify-between gap-1 sm:gap-2">
      <div class="flex items-center gap-1 sm:gap-2 p-1 sm:p-2 min-w-0">
        <span class="text-xs uppercase tb-text-muted shrink-0 truncate">
          {type.labelWithPosition(att.position)}
        </span>
        {#if att.isAttached()}
          <span class="font-medium text-sm whitespace-nowrap">
            {#if part}
              <PartLink {part} />
            {:else}
              {att?.name}
            {/if}
          </span>
          ·
          <span class="text-xs tb-text-muted">
            {m.time_since()}
            {att.fmtTime()}
          </span>
          <ServiceBadge due={due_list?.days} />
        {:else if part}
          <!-- the slot's latest row is detached: name the part that sat
               there, with the period it was on the gear -->
          <span class="font-medium text-sm whitespace-nowrap">
            {part.name}
          </span>
          ·
          <span class="text-xs tb-text-muted">{att.fmtTime()}</span>
        {/if}
        {#if attachments.length > 1 || (part && usages[part.usage].count != usages[att.usage].count)}
          <ShowMore bind:show_more title={m.partcard_history()} />
        {/if}
      </div>
      <div class="flex items-center gap-1 sm:gap-2 shrink-0">
        <!-- Menu area: compact on mobile -->
        {#if att.isAttached() && part}
          <Menu>
            <DropdownItem onclick={() => newService(part)}>
              {m.partcard_log_service()}
            </DropdownItem>
            <DropdownItem onclick={() => attachPart(part)}>
              {m.action_move()}
            </DropdownItem>
            <DropdownItem onclick={() => replacePart(att)}>
              {m.partcard_replace_type({ type: type.localizedName() })}
            </DropdownItem>
          </Menu>
        {:else}
          <XsButton onclick={() => replacePart(att)}>
            {m.partcard_add()}
          </XsButton>
        {/if}
      </div>
    </div>

    <!-- Current stats -->
    {#if att.isAttached()}
      <UsageChips id={part.usage} ref={part.id} {due_list} />
    {/if}

    <!-- History cards -->
    {#if show_more}
      <div class="mt-3 flex flex-col gap-1 sm:gap-2 p-2 sm:p-3">
        <!-- History: compact padding on mobile -->
        {#each list as { att: a, part: p } (a.idx)}
          <div
            class="rounded-lg border opacity-70 p-1 sm:p-2"
            class:tb-surface-primary={oppositeColor === "primary"}
            class:tb-surface-secondary={oppositeColor === "secondary"}
          >
            <div class="flex items-center justify-between gap-1 sm:gap-2">
              <!-- History card header: compact spacing -->
              <div class="flex items-center gap-1 sm:gap-2 min-w-0">
                <span class="font-medium text-sm truncate">
                  {#if p}
                    <PartLink part={p} />
                  {:else}
                    {a.name}
                  {/if}
                </span>
                <span class="text-xs tb-text-muted shrink-0">
                  {a.fmtTime()}
                </span>
              </div>
              {#if p && p.disposed_at == undefined}
                <div class="shrink-0">
                  <Menu>
                    <DropdownItem onclick={() => newService(p)}>
                      {m.partcard_log_service()}
                    </DropdownItem>
                    <DropdownItem onclick={() => attachPart(p)}>
                      {m.action_attach()}
                    </DropdownItem>
                    <DropdownItem onclick={() => replacePart(a)}>
                      {m.partcard_duplicate_part()}
                    </DropdownItem>
                  </Menu>
                </div>
              {/if}
            </div>
            <UsageChips id={a.usage} ref={a.idx} />
          </div>
        {/each}
      </div>
    {/if}

    <!-- Child cards nested inside -->
    {#if children.length > 0}
      <div class="mt-3 flex flex-col gap-1 sm:gap-2">
        <!-- Children: compact gap on mobile -->
        {#each children as child (child.type.id + (child.position ?? ""))}
          <PartCard {...child} color={oppositeColor} />
        {/each}
      </div>
    {/if}
  </Card>
{/if}
