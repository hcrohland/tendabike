<script lang="ts">
  import { stateValues } from "../lib/mapable.svelte";
  import type { Part } from "../lib/part";
  import {
    plans,
    plansForAssembly,
    planCmp,
    planKey,
  } from "../lib/serviceplan";
  import { getCategory, types } from "../lib/types.svelte";
  import PlanBlock from "./PlanBlock.svelte";

  interface Props {
    part?: Part | undefined;
  }

  let { part: gear }: Props = $props();
  let planlist = $derived(
    (gear
      ? plansForAssembly(gear)
      : stateValues(plans).filter(
          (p) => types[p.what].main == getCategory()!.main,
        )
    ).sort(planCmp),
  );
</script>

<div class="flex flex-col gap-3">
  {#each planlist as plan (planKey(plan))}
    <PlanBlock {plan} />
  {/each}
</div>
