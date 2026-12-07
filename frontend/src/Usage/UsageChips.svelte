<script lang="ts">
  import { m } from "../../paraglide/messages";
  import type { Due, limit_keys } from "../lib/serviceplan";
  import { fmtHours, fmtNumber } from "../lib/utils";
  import { displayMetrics, Usage, usages } from "../lib/usage";
  import Chip from "../Widgets/Chip.svelte";

  let {
    id,
    usage = $bindable(),
    ref,
    gridclass = "md:grid-cols-6 grid-cols-3",
    due_list,
  }: {
    id?: string;
    usage?: Usage;
    ref?: string | number;
    gridclass?: string;
    due_list?: Partial<Record<limit_keys, Due>>;
  } = $props();

  let currentUsage = $derived.by(() => {
    if (usage) return usage;
    if (id && usages[id]) return usages[id];
    return new Usage();
  });

  // The chips render from the Usage module's metrics door: the fallback
  // rules and unit conversions live there, the views only format.
  let metrics = $derived(displayMetrics(currentUsage));

  let ridesHref = $derived.by(() => (ref ? "/activities/" + ref : undefined));
</script>

<div class={"grid gap-2 m-2 " + gridclass}>
  <Chip
    value={fmtNumber(metrics.rides)}
    label={m.usage_rides()}
    href={ridesHref}
    due={due_list?.rides}
  />
  <Chip value={fmtHours(metrics.hours)} label="h" due={due_list?.hours} />
  <Chip
    value={fmtNumber(Math.round(metrics.km))}
    label="km"
    due={due_list?.km}
  />
  <Chip value={fmtNumber(metrics.climb)} label="↑m" due={due_list?.climb} />
  <Chip value={fmtNumber(metrics.descend)} label="↓m" due={due_list?.descend} />
  {#if metrics.energy > 0}
    <Chip value={fmtNumber(metrics.energy)} label="kJ" due={due_list?.kJ} />
  {/if}
</div>
