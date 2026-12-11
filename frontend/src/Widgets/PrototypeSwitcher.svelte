<!--
	PROTOTYPE — throwaway variant switcher for the CSV import preview
	prototype. High-contrast pill, obviously not part of the design under
	evaluation. Hidden in production builds. Delete with the ImportPrototype
	folder once a variant wins.
-->

<script lang="ts">
  import { page } from "$app/state";
  import { goto } from "$app/navigation";
  import { onMount, onDestroy } from "svelte";

  let {
    variants,
    current,
  }: {
    variants: { key: string; name: string }[];
    current: string;
  } = $props();

  const isDev = import.meta.env.DEV;

  function cycle(delta: number) {
    const i = variants.findIndex((v) => v.key === current);
    const next = variants[(i + delta + variants.length) % variants.length];
    goto(`${page.url.pathname}?variant=${next.key}`, {
      replaceState: true,
    });
  }

  function onKeydown(e: KeyboardEvent) {
    const t = e.target as HTMLElement;
    if (t.closest("input, textarea, select, [contenteditable]")) return;
    if (e.key === "ArrowLeft") cycle(-1);
    if (e.key === "ArrowRight") cycle(1);
  }

  onMount(() => window.addEventListener("keydown", onKeydown));
  onDestroy(() => window.removeEventListener("keydown", onKeydown));

  const label = $derived(
    variants.find((v) => v.key === current) ?? variants[0],
  );
</script>

{#if isDev}
  <div
    class="fixed bottom-4 left-1/2 -translate-x-1/2 z-[100] flex items-center gap-2 rounded-full bg-gray-900 text-white px-4 py-2 shadow-lg"
  >
    <button
      class="px-2 cursor-pointer"
      onclick={() => cycle(-1)}
      aria-label="Previous variant"
    >
      ←
    </button>
    <span class="text-sm font-medium whitespace-nowrap">
      {label.key} — {label.name}
      <span class="opacity-60">({current})</span>
    </span>
    <button
      class="px-2 cursor-pointer"
      onclick={() => cycle(1)}
      aria-label="Next variant"
    >
      →
    </button>
  </div>
{/if}
