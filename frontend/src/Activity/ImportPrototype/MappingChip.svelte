<!--
	PROTOTYPE — one field-mapping chip: the activity field's label above the
	select for the CSV column that feeds it. Used by variant C's field-mapping
	card (identity row + metrics grid). Throwaway.
-->

<script lang="ts">
  import { FIELD_LABELS, type Field } from "./data";

  let {
    field,
    value,
    options,
    onchange,
  }: {
    field: Field;
    value: string;
    options: string[];
    onchange: (value: string) => void;
  } = $props();
</script>

<label
  class="tb-fill rounded-lg px-2 py-1 sm:px-3 sm:py-2 text-xs flex flex-col gap-1"
>
  <span class="font-medium">{FIELD_LABELS[field]}</span>
  <select
    class="border tb-border rounded text-xs p-1 cursor-pointer bg-transparent"
    {value}
    onchange={(e) => onchange((e.currentTarget as HTMLSelectElement).value)}
  >
    <option value="">—</option>
    {#each options as h}
      <option value={h}>{h}</option>
    {/each}
  </select>
</label>
