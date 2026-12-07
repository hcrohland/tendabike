<!--
	tendabike - the bike maintenance tracker

	Copyright (C) 2023  Christoph Rohland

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
  import { Modal, P, Heading, Button } from "flowbite-svelte";
  import { myfetch, handleError, icons } from "../lib/utils";
  import { getUser } from "../lib/user.svelte";
  import {
    getOnboardingStatus,
    setOnboardingStatus,
  } from "../lib/onboarding.svelte";
  import { parts } from "../lib/part";
  import { stateValues } from "../lib/mapable.svelte";
  import {
    providerMeta,
    onboardingGearUrl,
    onboardingSyncUrl,
    onboardingPostponeUrl,
    type Provider,
  } from "../lib/provider.svelte";
  import ProviderMark from "./ProviderMark.svelte";
  import NeutralButton from "./NeutralButton.svelte";
  import { m } from "../../paraglide/messages";

  let open = $state(getOnboardingStatus() === "pending");

  /// The dialog is only open for a known user in pending status, so the
  /// provider (and with it the branding) is derived from the current user.
  let provider = $derived((getUser()?.provider ?? "strava") as Provider);
  let meta = $derived(providerMeta[provider]);

  let loading = $state(false);

  /// The gear chips derive from the rider's live parts state (spec #1131):
  /// the imported parts arrive as the op's `Summary` frame (the route
  /// answers 204 — no response body), and a pending rider's parts map is
  /// effectively just the imported gear — all gear in state, no diffing.
  let gear = $derived(
    stateValues(parts)
      .filter((p) => !p.disposed_at)
      .map((p) => ({ name: p.name, what: p.what })),
  );

  /// The import-once guard (spec #829): the gear import fires on dialog
  /// open, at most once per mount — a re-render must not re-trigger it.
  let gearImported = $state(false);

  /// Step 1 (spec #829): on dialog open, import the gear from the
  /// provider. No activity sync is queued — the user decides on that with
  /// the CTA. The route answers 204: the chips arrive by frame.
  $effect(() => {
    if (open && !gearImported) {
      gearImported = true;
      importGear();
    }
  });

  async function importGear() {
    loading = true;
    try {
      await myfetch(onboardingGearUrl, "POST");
    } catch (e) {
      handleError(e as Error);
    } finally {
      loading = false;
    }
  }

  /// Step 2 (spec #829): queue the activity sync and close the dialog.
  /// The route answers 204 (spec #1131): the status transition is the
  /// client's to record.
  async function importActivities() {
    loading = true;
    try {
      await myfetch(onboardingSyncUrl, "POST");
      setOnboardingStatus("completed");
      open = false;
    } catch (e) {
      handleError(e as Error);
    } finally {
      loading = false;
    }
  }

  /// ESC on the welcome dialog (spec #974): the same effect as Skip for
  /// Now — record the postponement. The dialog stays open until the write
  /// lands (it closes on success), so a failed postponement cannot leave
  /// the dialog closed on a still-`pending` rider (it would reopen on the
  /// next load).
  function onEscape(ev: Event) {
    if (loading) return;
    ev.preventDefault();
    skipSync();
  }

  /// Postpone the historic import (spec #974): the onboarding status
  /// becomes `initial_sync_postponed` — the import is postponed, not
  /// cancelled, and the provider-agnostic entry points (the top-bar
  /// Import Activities button, the user menu's Sync → Import Historic
  /// Activities) serve the user later. The route answers 204 (spec
  /// #1131): the status transition is the client's to record.
  async function skipSync() {
    loading = true;
    try {
      await myfetch(onboardingPostponeUrl, "POST");
      setOnboardingStatus("initial_sync_postponed");
      open = false;
    } catch (e) {
      handleError(e as Error);
    } finally {
      loading = false;
    }
  }
</script>

<Modal
  bind:open
  size="lg"
  autoclose={false}
  dismissable={false}
  outsideclose={false}
  oncancel={onEscape}
>
  <div
    class="rounded-lg border-2 overflow-hidden"
    style="border-color:{meta.accent}"
  >
    <div
      class="p-3 text-white flex items-center gap-2"
      style="background:{meta.accent}"
    >
      <ProviderMark {provider} colored />
      <span class="font-semibold">
        {m.initialsync_header({ provider: meta.name })}
      </span>
    </div>
    <div class="p-4 sm:p-6 tb-surface-primary">
      <div class="text-center">
        <Heading tag="h3" class="mb-5 text-lg font-normal">
          {m.initialsync_welcome()}
        </Heading>
        <P class="mb-4 text-left">
          {m.initialsync_question({ provider: meta.name })}
        </P>
        <P class="mb-6 text-left text-sm">
          {m.initialsync_desc1()}
        </P>
        <P class="mb-6 text-left text-sm">
          {m.initialsync_desc2()}
        </P>
        {#if provider === "strava"}
          <P class="mb-6 text-left text-sm">
            {m.initialsync_desc3({
              sync: m.header_sync(),
              historic: m.header_import_historic(),
            })}
          </P>
        {/if}
        <P class="mb-6 text-left text-sm">
          {m.initialsync_desc4()} <br />
        </P>
        {#if gear.length > 0}
          <!-- The gear the import discovered (spec #829): compact chips in a
               flex-wrap row, shown once the gear import's response lands. -->
          <div class="mb-6 text-left">
            <div class="text-xs font-medium uppercase tracking-wide mb-2">
              {m.initialsync_gear()}
            </div>
            <div class="flex flex-wrap gap-2">
              {#each gear as item (item.name)}
                <span
                  class="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-full text-sm border tb-surface-secondary"
                >
                  <!-- The part type's flaticon (mountain-bike for a bike,
                       run for a shoe, ...) via the shared icons map. -->
                  <i class={icons.get(item.what)}></i>
                  {item.name}
                </span>
              {/each}
            </div>
          </div>
        {/if}
        <!-- The CTA and the skip are visible alongside the gear
             chips: the user sees the imported gear and decides on the
             activity sync in one screen (spec #829). The skip is
             provider-agnostic (spec #974). -->
        <div class="flex justify-center gap-4">
          {#if provider === "strava"}
            <Button
              color="orange"
              disabled={loading}
              onclick={importActivities}
            >
              {loading ? m.action_importing() : m.header_import_activities()}
            </Button>
          {:else}
            <NeutralButton disabled={loading} onclick={importActivities}>
              {loading ? m.action_importing() : m.header_import_activities()}
            </NeutralButton>
          {/if}
          <NeutralButton disabled={loading} onclick={skipSync}>
            {m.initialsync_skip()}
          </NeutralButton>
        </div>
      </div>
    </div>
  </div>
</Modal>
