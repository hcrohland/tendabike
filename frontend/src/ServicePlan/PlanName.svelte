<script lang="ts">
  import { ServicePlan, isTemplate, isGearLevel } from "../lib/serviceplan";
  import { getCategory, types } from "../lib/types.svelte";
  import { part_at } from "../lib/attachment";
  import { parts } from "../lib/part";
  import { m } from "../../paraglide/messages";

  interface Props {
    plan: ServicePlan | undefined;
  }

  let { plan }: Props = $props();

  let partlink = $derived(plan?.part ? parts[plan.part].partLink() : "");

  // the label names the plan's type (with slot) when the plan targets a
  // type, not the part itself: a generic plan (no part) across the gear,
  // or a gear-level plan whose type differs from the part's own type; a
  // part-specific plan names the part itself
  let gearLevel = $derived(
    plan?.what != 0 &&
      (plan?.part == null || isGearLevel(plan, parts[plan.part])),
  );
</script>

{#if plan}
  {plan.name}
  {m.planname_for()}
  {#if gearLevel}
    {#if plan.part}
      <a href="/part/{part_at(plan.part, plan.what, plan.position)}">
        {types[plan.what].human_name(plan.position)}
      </a>
    {:else}
      {types[plan.what].human_name(plan.position)}
    {/if}
    {#if isTemplate(plan)}
      {m.attachform_of()} {getCategory()!.localizedAnyDative()}
    {:else}
      {m.attachform_of()} {@html partlink}
    {/if}
  {:else}
    {@html partlink}
  {/if}
{/if}
