<script lang="ts">
  import * as m from "../paraglide/messages";
  import { GithubSolid } from "flowbite-svelte-icons";
  import { getEnabledProviders, providerMeta } from "./lib/provider.svelte";
  import ProviderMark from "./Widgets/ProviderMark.svelte";
</script>

<footer class="border-t tb-border-faint py-4 px-6 mt-8">
  <div class="flex items-center justify-between text-sm">
    <nav class="flex gap-4 tb-text-muted">
      <a href="/about" class="hover:underline">{m.footer_about()}</a>
      <a href="/data-protection" class="hover:underline"
        >{m.footer_data_protection()}</a
      >
    </nav>
    <div class="flex items-center gap-3 tb-text-faint">
      <span>© Christoph Rohland 2019-2026</span>
      <a
        href="https://github.com/hcrohland/tendabike"
        target="_blank"
        rel="noopener"
        aria-label="Source Code"
        class="hover:tb-text-strong"><GithubSolid size="sm" /></a
      >
      {#each getEnabledProviders() as p (p)}
        <a
          href={providerMeta[p].homepage}
          target="_blank"
          rel="noopener"
          aria-label={providerMeta[p].name}
        >
          {#if p === "strava"}
            <!-- The official "Compatible with Strava" badge: a footer-specific
                 asset, not the general provider mark. -->
            <img src="/strava_compatible_black.png" alt="" class="h-6 w-auto" />
          {:else}
            <ProviderMark provider="icu" size="sm" />
          {/if}
        </a>
      {/each}
    </div>
  </div>
</footer>
