import { myfetch } from "./utils";

/// The activity providers a user can connect with (spec #760): one per
/// user, set at signup, immutable. The values are the wire encoding the
/// backend's `GET /api/user` response carries in `user.provider`
/// (`'strava'` | `'icu'`).
export type Provider = "strava" | "icu";

/// The per-provider branding the UI owns: the display name (a brand name,
/// not translated), the accent color the provider's chrome is painted in, and
/// the provider's public homepage — the target of the footer mark's link.
/// Presentation metadata lives here, not in the provider crate: the UI already
/// owns the provider's name, accent, and icon, and a homepage is a
/// presentation concern (where the badge points).
export interface ProviderMeta {
  name: string;
  accent: string;
  homepage: string;
}

export const providerMeta: Record<Provider, ProviderMeta> = {
  strava: {
    name: "Strava",
    accent: "#fc4c02",
    homepage: "https://www.strava.com",
  },
  icu: {
    name: "intervals.icu",
    accent: "#18181b",
    homepage: "https://intervals.icu",
  },
};

/// The provider's OAuth entry point: `/strava/login` or `/icu/login`.
export function loginUrl(provider: Provider): string {
  return `/${provider}/login`;
}

/// The onboarding gear import (spec #829, the first step):
/// `/api/onboarding/gear`.
export const onboardingGearUrl = "/api/onboarding/gear";

/// The onboarding activity sync (spec #829, the second step):
/// `/api/onboarding/sync`.
export const onboardingSyncUrl = "/api/onboarding/sync";

/// The onboarding postponement (spec #974):
/// `/api/onboarding/postpone`.
export const onboardingPostponeUrl = "/api/onboarding/postpone";

/// The onboarding status read (spec #1131): `/api/onboarding/status` —
/// the client's gating source for the dialog and the header (the status
/// lives in the provider layer, not the user record).
export const onboardingStatusUrl = "/api/onboarding/status";

/// The provider of a prefixed activity id (the `ActivityId` model,
/// spec #760): `icu:` ids are intervals.icu's, everything else is
/// Strava's.
export function providerOfActivityId(id: string): Provider {
  return id.startsWith("icu:") ? "icu" : "strava";
}

/// The load status of the enabled providers: `loading` until
/// [`loadProviders`] settles, then `ready` (a successful fetch — the set
/// may be empty: the instance runs offline) or `error` (the fetch failed).
let status = $state<"loading" | "ready" | "error">("loading");

/// The enabled providers: the runtime subset the server was configured
/// with, as wire values in the backend's `Provider` enum order. Empty
/// while the fetch is in flight and after a failed fetch.
let enabled = $state<Provider[]>([]);

export function getProvidersStatus(): "loading" | "ready" | "error" {
  return status;
}

export function getEnabledProviders(): Provider[] {
  return enabled;
}

/// The offline state: a *successful* `/api/providers` fetch
/// that returned an empty enabled set. A failed fetch is a distinct error
/// state and is not offline.
export function isOffline(): boolean {
  return status === "ready" && enabled.length === 0;
}

/**
 * Load the enabled providers from `GET /api/providers`. The endpoint is
 * unauthenticated (the connect screen is the anonymous landing page) and
 * carries no user data — it is the instance's provider configuration. A
 * failed fetch surfaces through the error notification and leaves the
 * state in `error`: the connect screen renders its "couldn't load" state,
 * distinct from the offline message.
 */
export async function loadProviders(): Promise<void> {
  // The seam raises the toast on failure; the undefined guard below is the
  // state contract: a failed load leaves the state in `error`.
  const data = await myfetch("/api/providers")
    .then((d) => (Array.isArray(d) ? (d as Provider[]) : []))
    .catch(() => undefined);
  if (data === undefined) {
    enabled = [];
    status = "error";
  } else {
    enabled = data;
    status = "ready";
  }
}
