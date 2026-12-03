<script lang="ts">
  import { stateValues } from "../lib/mapable.svelte";
  import type { Part } from "../lib/part";
  import { plans, plansForAssembly, planCmp } from "../lib/serviceplan";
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
  <!-- the key carries the resolved part: a position-less plan on a
  positioned type renders one row per attached position, and those
  clones share the plan's id -->
  {#each planlist as plan (plan.id + ":" + (plan.part ?? ""))}
    <PlanBlock {plan} />
  {/each}
</div>
