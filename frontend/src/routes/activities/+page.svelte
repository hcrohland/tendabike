<script lang="ts">
  import { page } from "$app/state";
  import Activities from "../../Activity/Activities.svelte";
  import PrototypeSwitcher from "../../Widgets/PrototypeSwitcher.svelte";
  import VariantA from "../../Activity/ImportPrototype/VariantA.svelte";
  import VariantB from "../../Activity/ImportPrototype/VariantB.svelte";
  import VariantC from "../../Activity/ImportPrototype/VariantC.svelte";

  // PROTOTYPE — throwaway gate: three variants of the CSV import preview
  // flow, switchable via ?variant=, on the existing /activities route.
  // Dev-only; delete with the ImportPrototype folder once a variant wins.
  const isDev = import.meta.env.DEV;
  const variants = [
    { key: "A", name: "Modal wizard" },
    { key: "B", name: "Field table" },
    { key: "C", name: "Field chips" },
  ];
  let variant = $derived(page.url.searchParams.get("variant") ?? "");
</script>

{#if isDev && variants.some((v) => v.key === variant)}
  {#if variant === "A"}
    <VariantA />
  {:else if variant === "B"}
    <VariantB />
  {:else}
    <VariantC />
  {/if}
  <PrototypeSwitcher {variants} current={variant} />
{:else}
  <Activities params={{ part: 0 }} />
{/if}
