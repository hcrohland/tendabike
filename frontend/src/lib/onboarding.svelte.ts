import { myfetch } from "./utils";
import { onboardingStatusUrl } from "./provider.svelte";

/// The onboarding status wire values (spec #1131): what `GET
/// /api/onboarding/status` answers — the rider's provider-owned first-run
/// state (the provider crate owns the lifecycle; the client reads it from
/// the dedicated endpoint, not from the user record).
export type OnboardingStatus =
  "pending" | "completed" | "initial_sync_postponed";

/// The current rider's onboarding status, as Svelte 5 state. `undefined`
/// until the load settles (the layout's `initData` fires it; the dialog
/// and the header gate on it). The state lives in the module and is read
/// via [`getOnboardingStatus`] (the module may not export `$state`
/// directly), replaced via [`setOnboardingStatus`] — the transitions the
/// onboarding routes drive land here without a reload.
let status = $state<OnboardingStatus | undefined>(undefined);

export function getOnboardingStatus(): OnboardingStatus | undefined {
  return status;
}

/// Record a status transition the client just drove (the sync's
/// completed, the postpone's initial-sync-postponed): the routes answer
/// 204 (no body), so the client updates its own gate.
export function setOnboardingStatus(value: OnboardingStatus): void {
  status = value;
}

/**
 * Load the rider's onboarding status from `GET /api/onboarding/status`
 * (spec #1131) — the dialog's and the header's gating source. A failed
 * fetch surfaces through the error notification and leaves the status
 * unset (the dialog stays closed: gating defaults to "nothing to do",
 * the safe side for a once-per-lifetime flow).
 */
export async function loadOnboardingStatus(): Promise<void> {
  // The seam raises the toast on failure; the undefined guard below is the
  // gating contract: a failed load leaves the status unset.
  const data = await myfetch(onboardingStatusUrl)
    .then((d) => d as OnboardingStatus)
    .catch(() => undefined);
  if (data !== undefined) {
    status = data;
  }
}
