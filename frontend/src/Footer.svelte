<script lang="ts">
  import * as m from "../paraglide/messages";
  import { GithubSolid } from "flowbite-svelte-icons";
  import { getEnabledProviders, providerMeta } from "./lib/provider.svelte";
</script>

<footer class="border-t tb-border-faint py-4 px-6 mt-8">
  <div class="flex items-center justify-between text-sm">
    <nav class="flex gap-4 tb-text-muted">
      <a href="/about" class="hover:underline">{m.footer_about()}</a>
      <a href="/data-protection" class="hover:underline">
        {m.footer_data_protection()}
      </a>
    </nav>
    <div class="flex items-center gap-3 tb-text-faint">
      <span>© Christoph Rohland 2019-2026</span>
      <a
        href="https://github.com/hcrohland/tendabike"
        target="_blank"
        rel="noopener"
        aria-label="Source Code"
        class="hover:tb-text-strong"
      >
        <GithubSolid size="md" />
      </a>
      {#each getEnabledProviders() as p (p)}
        <a
          href={providerMeta[p].homepage}
          target="_blank"
          rel="noopener"
          aria-label={providerMeta[p].name}
        >
          {#if p === "strava"}
            <!-- The official white "Compatible with Strava" badge: a
                 footer-specific asset, not the general provider mark. White
                 needs a gray backing in light mode (it vanishes on the light
                 footer); on the dark footer the white badge shows as-is. -->
            <img
              src="/strava_compatible_white.png"
              alt="Compatible with Strava"
              class="h-5 w-auto px-1 py-0.5 rounded bg-tb-400 dark:bg-transparent"
            />
          {:else}
            <!-- The icu mark: a little larger than the general sm mark, with
                 padding, so it reads as a chip alongside the Strava badge. -->
            <span
              class="inline-flex items-center rounded bg-tb-200 px-1.5 py-0.5 text-[11px] font-bold text-black dark:bg-white/10 dark:text-white"
            >
              intervals.icu
            </span>
          {/if}
        </a>
      {/each}
    </div>
  </div>
</footer>
