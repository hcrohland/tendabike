<script lang="ts">
  import type { Color } from "./color.js";

  let {
    color,
    class: extraClass = "",
    children,
  }: {
    color: Color;
    class?: string;
    children: import("svelte").Snippet;
  } = $props();
</script>

<div
  class={"rounded-lg " + (extraClass ? extraClass : "")}
  class:tb-surface-primary={color === "primary"}
  class:tb-surface-secondary={color === "secondary"}
>
  {@render children()}
</div>
