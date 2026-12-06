<script lang="ts">
  import { ButtonGroup, InputAddon, Select } from "flowbite-svelte";
  import DateTime from "../Widgets/DateTime.svelte";
  import { localizePosition, type Position } from "../lib/types.svelte";
  import { Part } from "../lib/part";
  import { prev_attach_time, att_at } from "../lib/attachment";
  import SelectPart from "../Widgets/SelectPart.svelte";
  import { m } from "../../paraglide/messages";

  let {
    part,
    time = $bindable(),
    gear = $bindable(),
    position = $bindable(),
  }: {
    part: Part;
    time: Date;
    gear?: number | undefined;
    position?: Position | undefined;
  } = $props();

  let type = $derived(part.type());

  // a single-slot type occupies exactly one slot: set it when the form
  // opens
  // svelte-ignore state_referenced_locally
  if (position === undefined && type.positions.length === 1) {
    position = type.positions[0];
  }

  // the gear already carries this type at a slot: prefill the slot from
  // the gear's live row when the user has not chosen one
  $effect(() => {
    // flowbite's Select normalizes an unchosen binding to "" (the
    // placeholder), so treat "" as unchosen too
    if (gear == null || position) return;
    let att = att_at(gear, part.what);
    if (att) position = att.position;
  });

  // the boundaries of this part's rows and the slot's rows; the walk
  // button disables at the oldest boundary instead of jumping to the
  // part's purchase date (the clock button restores a walkable state)
  function prevdate(time: Date) {
    return prev_attach_time(time, part.id, gear, part.what, position);
  }
</script>

<div>
  <ButtonGroup>
    <InputAddon>{m.attachform_to()}</InputAddon>
    {#if type.positions.length > 1}
      <Select
        name="position"
        required
        bind:value={position}
        placeholder={m.attachform_select_position()}
        classes={{ select: "rounded-none" }}
      >
        {#each type.positions as p}
          <option value={p}>{localizePosition(p)}</option>
        {/each}
      </Select>
    {/if}
    <SelectPart {type} bind:part={gear} />
  </ButtonGroup>
</div>
<ButtonGroup>
  <InputAddon>{m.attachform_at()}</InputAddon>
  <DateTime bind:date={time} {prevdate} />
</ButtonGroup>
