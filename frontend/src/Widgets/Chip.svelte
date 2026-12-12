<!--
	tendabike - the bike maintenance tracker
	
	Copyright (C) 2023-2026 Christoph Rohland

	This program is free software: you can redistribute it and/or modify
	it under the terms of the GNU Affero General Public License as published
	by the Free Software Foundation, either version 3 of the License, or
	(at your option) any later version.

	This program is distributed in the hope that it will be useful,
	but WITHOUT ANY WARRANTY; without even the implied warranty of
	MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
	GNU Affero General Public License for more details.

	You should have received a copy of the GNU Affero General Public License
	along with this program.  If not, see <https://www.gnu.org/licenses/>.
	
 -->

<script lang="ts">
  import { Spinner } from "flowbite-svelte";
  import type { Due } from "../lib/serviceplan";
  import ServiceBadge from "./ServiceBadge.svelte";
  import * as m from "../../paraglide/messages";

  let {
    label,
    value,
    href = undefined,
    due = undefined,
    onclick = undefined,
    indicator = undefined,
    disabled = false,
    changed = undefined,
  }: {
    label: string;
    value: string;
    href?: string;
    due?: Due;
    onclick?: () => void;
    indicator?: string;
    disabled?: boolean;
    /// The field's old value: when set, the chip is flagged as changed —
    /// the uniform fill trades for a subtle accent tint (the situational
    /// color ADR-0019 leaves to the call site, gathered in one constant so
    /// every changed chip tints alike), plus a small badge with the old
    /// value, aria-labelled for screen readers. The value import's preview
    /// change highlighting (spec #1164, US 36).
    changed?: string;
  } = $props();

  let isButton = $derived(!!onclick && !disabled);
  let isLinked = $derived(!!href);

  /// The changed chip's accent tint in place of the uniform fill — one
  /// literal class set (the theme's convention: literal names, a light-mode
  /// step and a dark-mode step), shared by every variant.
  const CHANGED_FILL =
    "bg-blue-100 text-blue-900 dark:bg-blue-900 dark:text-blue-100";
  let fill = $derived(changed !== undefined ? CHANGED_FILL : "tb-fill");
</script>

{#snippet chipContent()}
  <ServiceBadge {due} pos="absolute -top-3 -right-0" />
  {#if changed !== undefined}
    <!-- The old-value badge: the corner position the service badge
         established, aria-labelled so screen readers hear the change, not
         just the bare old value. -->
    <span
      class="absolute -top-3 -right-0 z-10 rounded-full bg-blue-600 px-1.5 py-0.5 text-[10px] font-semibold leading-none text-white"
      aria-label={m.chip_changed({ value: changed })}
    >
      {changed}
    </span>
  {/if}
  <span class="font-semibold text-sm">
    {value}
  </span>
  <span class="font-normal text-xs uppercase tracking-wide">
    {label}
  </span>
  {#if indicator}
    {#if disabled}
      <span>
        <Spinner size="4" color="red" />
      </span>
    {:else}
      <span class="text-xs font-bold">
        {indicator}
      </span>
    {/if}
  {/if}
{/snippet}

{#if isButton && isLinked}
  <button
    {onclick}
    {disabled}
    class="cursor-pointer focus:outline-none focus:tb-focus-ring rounded-lg {fill} shrink-0 relative"
  >
    <a
      {href}
      class="flex items-center gap-1 px-2 py-1 sm:px-3 sm:py-2 text-reset no-underline w-full"
      onclick={(e) => e.stopPropagation()}
    >
      {@render chipContent()}
    </a>
  </button>
{:else if isButton}
  <button
    {onclick}
    {disabled}
    class="cursor-pointer focus:outline-none focus:tb-focus-ring rounded-lg {fill} shrink-0"
  >
    <div
      class="flex items-center gap-1 px-2 py-1 sm:px-3 sm:py-2 w-full relative"
    >
      {@render chipContent()}
    </div>
  </button>
{:else if isLinked}
  <div class="relative rounded-lg shrink-0 {fill}">
    <a
      {href}
      class="flex items-center gap-1 px-2 py-1 sm:px-3 sm:py-2 text-reset no-underline"
    >
      {@render chipContent()}
    </a>
  </div>
{:else}
  <div class="relative rounded-lg shrink-0 {fill}">
    <div class="flex items-center gap-1 px-2 py-1 sm:px-3 sm:py-2">
      {@render chipContent()}
    </div>
  </div>
{/if}
