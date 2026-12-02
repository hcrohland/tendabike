<script lang="ts">
  import { Select } from "flowbite-svelte";
  import { Type, getCategory, type Position } from "../lib/types.svelte";
  import { m } from "../../paraglide/messages";

  interface Result {
    type: Type;
    hook: number | undefined;
    position: string | undefined;
  }
  interface Props {
    onChange: (t: Type, h: number | undefined, p: Position | undefined) => void;
    with_body?: boolean;
    classes?: Record<string, string>;
  }

  let { onChange, with_body = false, ...rest }: Props = $props();

  let result: Result | undefined = $state();
</script>

<Select
  required
  bind:value={result}
  onchange={() =>
    onChange(
      result!.type,
      result!.hook,
      result!.position as Position | undefined,
    )}
  placeholder={m.typeform_choose_part()}
  {...rest}
>
  {#if with_body}
    <option value={{ type: getCategory()!, hook: null, position: undefined }}>
      {m.typeform_body()}
    </option>
  {/if}
  {#each getCategory()!.subtypes() as type}
    {#if type.positions.length > 0}
      {#each type.positions as pos}
        <option value={{ type, hook: type.hooks[0], position: pos }}>
          {type.labelWithPosition(pos)}
        </option>
      {/each}
    {:else}
      {#each type.hooks as hook}
        <option value={{ type, hook, position: undefined }}>
          {type.human_name(hook)}
        </option>
      {/each}
    {/if}
  {/each}
</Select>
