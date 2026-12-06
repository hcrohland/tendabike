<script lang="ts">
  import { Select } from "flowbite-svelte";
  import { Type, getCategory, type Position } from "../lib/types.svelte";
  import { m } from "../../paraglide/messages";

  interface Result {
    type: Type;
    position: Position | undefined;
  }
  interface Props {
    onChange: (t: Type, p: Position | undefined) => void;
    with_body?: boolean;
    classes?: Record<string, string>;
  }

  let { onChange, with_body = false, ...rest }: Props = $props();

  let result: Result | undefined = $state();
</script>

<Select
  required
  bind:value={result}
  onchange={() => onChange(result!.type, result!.position)}
  placeholder={m.typeform_choose_part()}
  {...rest}
>
  {#if with_body}
    <option value={{ type: getCategory()!, position: undefined }}>
      {m.typeform_body()}
    </option>
  {/if}
  {#each getCategory()!.subtypes() as type}
    {#each type.positions as pos}
      <option value={{ type, position: pos }}>
        {type.labelWithPosition(pos)}
      </option>
    {:else}
      <option value={{ type, position: undefined }}>
        {type.localizedName()}
      </option>
    {/each}
  {/each}
</Select>
