/**
 * The notification state module: the unified client model over three
 * lifecycles.
 *
 *   ephemeral  — client-only toasts; dismiss deletes; never in history/badge.
 *   transient  — server-stored; in the panel while present, in the badge;
 *                dismiss = `read` API (the frame's tombstone removes it).
 *   persistent — server-stored; in the panel, in the badge while unread;
 *                dismiss = `read` API (stays, shown as read).
 *
 * Server notifications merge through `updateSummary` (the notifications map);
 * frames are idempotent by id. Ephemeral toasts are created locally by the
 * `error()` door.
 */
import { mapableState, stateValues } from "./mapable.svelte";
import { getUser } from "./user.svelte";
import { myfetch } from "./utils";

/// The `kind` tag of a notification (the discriminant of the kind union).
export type NotificationKindName =
  | "sub_request"
  | "sub_response"
  | "sub_cancelled"
  | "part_registered"
  | "part_unregistered"
  | "stubs_skipped";

/// The data payload of a notification kind (the `data` field in the JSON).
/// Present for all kinds except `stubs_skipped`. Fields are non-optional:
/// the Rust type guarantees them.
export type NotificationKindData = {
  subscription_id?: number;
  shop_id?: number;
  shop_name?: string;
  part_id?: number;
  part_name?: string;
};

/// The wire shape of a server notification. The kind is flattened into the
/// notification: `kind` is the tag string and `data` carries the variant's
/// fields (matching the Rust `#[serde(flatten)]` on the adjacently-tagged enum).
export type Notification = {
  id: string;
  recipient: number;
  lifecycle: "transient" | "persistent";
  kind: NotificationKindName;
  data?: NotificationKindData;
  message?: string;
  state: "new" | "seen";
  created_at: string;
};

/// A client-only ephemeral toast.
export type Toast = {
  id: string;
  kind: "error";
  message: string;
  created_at: number;
};

/// The server notification collection, keyed by id. Fed by `updateSummary`.
export const notifications = mapableState<Notification>("id");

/// Ephemeral toasts: a separate `$state` array, never in the mapable
/// collection, never in the badge or history.
let toasts = $state<Toast[]>([]);

let toastSeq = 0;

/**
 * Doors — derived views and actions, exposed as functions.
 */

/// The ephemeral toasts, newest first.
export function toastsDoor(): Toast[] {
  return [...toasts].reverse();
}

/// The server notifications (transient + persistent), newest first.
/// Filtered to the current user's notifications only (recipient guard).
export function history(): Notification[] {
  const uid = getUser()?.id;
  return stateValues(notifications)
    .filter((n) => n.recipient === uid)
    .sort(
      (a, b) =>
        new Date(b.created_at).getTime() - new Date(a.created_at).getTime(),
    );
}

/// The badge count: unread persistent + all transient (transient are always
/// "unread" until the tombstone removes them). Filtered to the current
/// user's notifications only (recipient guard).
export function unread(): number {
  const uid = getUser()?.id;
  return stateValues(notifications).filter(
    (n) =>
      n.recipient === uid &&
      (n.lifecycle === "transient" ||
        (n.lifecycle === "persistent" && n.state === "new")),
  ).length;
}

/// Dismiss a notification: the lifecycle decides the outcome.
///   ephemeral  → deleted locally
///   transient  → `read` API (tombstone removes it)
///   persistent → `read` API (stays as seen)
export function dismiss(id: string) {
  // Ephemeral toast?
  const idx = toasts.findIndex((t) => t.id === id);
  if (idx !== -1) {
    toasts = toasts.filter((t) => t.id !== id);
    return;
  }
  // Server notification: call the read API.
  const n = notifications[id];
  if (!n) return;
  apiRead(id);
}

/// Mark all server notifications as read.
export function readAll() {
  // Fire-and-forget: the seam raises the toast on failure; the swallow
  // keeps the rejection from surfacing as an unhandled rejection.
  myfetch("/api/notification/read-all", "POST").catch(() => undefined);
}

/// Delete a notification: removes it from the history. The tombstone rides
/// the stream frame and removes the row. Applies to any of the user's
/// notifications (transient or persistent) — `dismiss` is the read path.
export function deleteNotification(id: string) {
  // Fire-and-forget: the seam raises the toast on failure; the swallow
  // keeps the rejection from surfacing as an unhandled rejection.
  myfetch("/api/notification/" + id, "DELETE").catch(() => undefined);
}

/// The ephemeral door: create a local error toast.
export function error(message: string) {
  toastSeq++;
  toasts = [
    ...toasts,
    { id: "toast_" + toastSeq, kind: "error", message, created_at: Date.now() },
  ];
}

/// Clear all ephemeral toasts.
export function clearToasts() {
  toasts = [];
}

/// Read a single notification (lifecycle-aware: persistent → mark seen,
/// transient → delete). The change rides the stream frame.
async function apiRead(id: string) {
  // Fire-and-forget from `dismiss`: the seam raises the toast on failure;
  // the swallow keeps the rejection from surfacing as an unhandled
  // rejection.
  await myfetch("/api/notification/" + id + "/read", "POST").catch(
    () => undefined,
  );
}
