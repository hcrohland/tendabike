import { myfetch } from "./utils";
import { refresh, updateSummary, type Summary } from "./user.svelte";
import { getShop } from "./shop.svelte";
import {
  type Notification,
  type NotificationKindName,
} from "./notification.svelte";

/// The native EventSource is not available in jsdom, so the suite injects a
/// stand-in factory; the app uses the native one. The seam is the surface
/// the stream uses, nothing more.
export type EventSourceLike = Pick<
  EventSource,
  "onopen" | "onmessage" | "onerror" | "close"
>;
export type EventSourceFactory = (url: string) => EventSourceLike;

/// The session-scoped SSE endpoint: each `data:` frame carries the full
/// `Summary` JSON of one completed executor message, no envelope. Personal
/// mode → the bare endpoint; shop mode → the owner-only shop-scoped endpoint.
/// Derived from `getShop()` at open time, so the stream is
/// reactive to shop state: the caller's effect reads the shop through this
/// and re-runs (re-opening) when it changes.
function streamUrl(): string {
  const shop = getShop();
  return shop ? "/api/user/stream?shop=" + shop.id : "/api/user/stream";
}

/// Consecutive failed opens before the stream probes liveness with a real
/// fetch: `EventSource` never exposes the response status, so the probe is
/// the only way to let the 401 → login redirect fire.
const maxFailedOpens = 5;

/// The catch-up snapshot's bounded retry (spec §7: "retried on failure"):
/// the first attempt plus two retries, spaced at the native `EventSource`
/// reconnect cadence (~3s). Upserts keep flowing on the live stream in the
/// meantime; deletions wait for the snapshot.
const snapshotRetries = 2;
const snapshotRetryDelay = 3000;

let active: UserStream | undefined;

/// The session's hydration state: `true` once the initial catch-up snapshot
/// (`initData`) has landed. It is a property of the *session*, not the stream
/// instance, so it persists across stream re-opens (a shop change re-runs the
/// caller's effect and opens a fresh source). `startStream` seeds each new
/// stream from it, so a stream opened after hydration applies frames
/// immediately — regardless of whether `markHydrated` ran before or after
/// `startStream` in the caller's effect.
let hydrated = false;

/// Open the user stream and keep it open. The stream opens **only for an
/// authenticated user** (the caller gates it on `getUser()`) — an anonymous
/// session gets the About page, never a stream. The initial catch-up
/// snapshot is the session init's (it runs in parallel with this connect);
/// every *reconnect* open re-runs the snapshot and passes it to
/// `onSnapshot`, so the caller can keep the avatar spinner in step.
export function startStream(
  onSnapshot: (p: Promise<void>) => void = () => {},
  factory: EventSourceFactory = (url) => new EventSource(url),
): void {
  stopStream();
  active = new UserStream(factory, onSnapshot, hydrated);
  active.start();
}

/// Close the stream on unmount.
export function stopStream() {
  active?.stop();
  active = undefined;
}

/// The initial hydration (the session init's catch-up snapshot) has landed:
/// record it for the session and flush the frames that raced it on the active
/// stream. A frame that arrived while the snapshot was in flight must not be
/// clobbered by the snapshot's full replace.
export function markHydrated() {
  hydrated = true;
  active?.flush();
}

/// Reset the session's hydration state. Test seam: each suite test is a fresh
/// session, so the flag (module state shared across the suite) starts `false`.
export function resetHydrated() {
  hydrated = false;
}

/// A frame listener: invoked by the stream's frame handler with each
/// `Summary` frame it applies. The general seam the non-Summary refresh
/// doors build on (ADR-0020): a door registers here and filters for the
/// notification kinds it re-fetches on.
export type FrameListener = (frame: Summary) => void;

let frameListeners: FrameListener[] = [];

/// Register a frame listener; the stream's frame handler invokes it with
/// each `Summary` frame. Returns the unsubscribe function.
export function onFrame(listener: FrameListener): () => void {
  frameListeners.push(listener);
  return () => {
    const i = frameListeners.indexOf(listener);
    if (i >= 0) frameListeners.splice(i, 1);
  };
}

/// The shared door helper (ADR-0020), built on the frame-listener registry:
/// invoke `callback` with a frame when it carries a notification of one of
/// the caller-named `kinds`. A burst of matching frames coalesces into a
/// single debounced callback — trailing edge, so the callback receives the
/// burst's last frame, from which the caller reads the affected shop id on
/// the notification for scoping. A frame with no matching kind (including a
/// tombstone) is ignored. Returns the unsubscribe function, which also
/// cancels a pending burst.
export function onNotification(
  kinds: NotificationKindName[],
  callback: (frame: Summary) => void,
  debounceMs = 500,
): () => void {
  const wanted = new Set(kinds);
  let timer: ReturnType<typeof setTimeout> | undefined;
  const off = onFrame((frame) => {
    const matches = Object.values(frame.notifications).some(
      (n) => n !== null && wanted.has(n.kind),
    );
    if (!matches) return;
    if (timer !== undefined) clearTimeout(timer);
    timer = setTimeout(() => {
      timer = undefined;
      callback(frame);
    }, debounceMs);
  });
  return () => {
    if (timer !== undefined) clearTimeout(timer);
    off();
  };
}

/// The shop id a notification is scoped to, if any: the five shop-scoped
/// kinds carry it in their data; the others (stubs_skipped) do not.
function kindShopId(n: Notification): number | undefined {
  switch (n.kind) {
    case "sub_request":
    case "sub_response":
    case "sub_cancelled":
    case "part_registered":
    case "part_unregistered":
      return n.data?.shop_id;
    case "stubs_skipped":
      return undefined;
  }
}

/// The shop-scoping guard the non-Summary refresh doors use: whether a frame
/// carries a notification whose shop id matches the shop named `id`. A door
/// re-fetches only when a notification in the frame touches the shop it
/// shows, so the owner's tabs on other shops stay quiet.
export function frameTouchesShop(
  frame: Summary,
  id: number | undefined,
): boolean {
  return (
    id != null &&
    Object.values(frame.notifications).some(
      (n) => n !== null && kindShopId(n) === id,
    )
  );
}

class UserStream {
  private es: EventSourceLike | undefined;
  private failedOpens = 0;
  private opened = false;
  private hydrated: boolean;
  private pending: Summary[] = [];
  private stopped = false;

  constructor(
    private factory: EventSourceFactory,
    private onSnapshot: (p: Promise<void>) => void,
    /// Seeded from the session's hydration state (`startStream`): a stream
    /// opened after the initial snapshot landed applies frames immediately
    /// instead of buffering them for a `flush` that the caller may never run.
    hydrated = false,
  ) {
    this.hydrated = hydrated;
  }

  start() {
    const es = this.factory(streamUrl());
    this.es = es;
    es.onopen = () => {
      if (this.stopped) return;
      this.failedOpens = 0;
      // The initial snapshot is the session init's (parallel with this
      // connect); every *reconnect* re-runs it, stream first, then snapshot.
      if (this.opened) this.onSnapshot(this.snapshot());
      this.opened = true;
    };
    es.onerror = () => {
      if (this.stopped) return;
      // A failed first open is silent: the native reconnect keeps trying,
      // and the liveness probe (below) is where a persistent failure —
      // including the 401 → login redirect — surfaces.
      this.failedOpens += 1;
      if (this.failedOpens >= maxFailedOpens) this.probe();
    };
    es.onmessage = (e: MessageEvent) => {
      if (this.stopped) return;
      const frame = JSON.parse(e.data) as Summary;
      if (!this.hydrated) {
        // The initial snapshot is in flight; buffer the frame so the
        // snapshot's full replace cannot clobber it.
        this.pending.push(frame);
        return;
      }
      this.applyFrame(frame);
    };
  }

  /// The initial snapshot has landed: merge the frames that raced it, in
  /// arrival order.
  flush() {
    if (this.stopped || this.hydrated) return;
    this.hydrated = true;
    for (const frame of this.pending) this.applyFrame(frame);
    this.pending = [];
  }

  /// The frame handler: merge the frame into state, then invoke every
  /// registered frame listener with it.
  private applyFrame(frame: Summary) {
    updateSummary(frame);
    for (const listener of [...frameListeners]) listener(frame);
  }

  /// The catch-up snapshot: the full summary the manual refresh uses, so a
  /// (re)connect reconciles anything the stream missed (stream first, then
  /// the snapshot). Retried on failure (spec §7) — upserts keep flowing on
  /// the live stream meanwhile, deletions wait for it.
  private snapshot(): Promise<void> {
    return this.snapshotAttempt(refresh(), 0);
  }

  /// One bounded snapshot attempt: on failure, wait out the retry spacing
  /// and try again, until the retry budget is spent (then the promise
  /// rejects, which the avatar spinner's `#await` banner surfaces).
  private snapshotAttempt(
    promise: Promise<void>,
    attempt: number,
  ): Promise<void> {
    return promise.catch((e: unknown) => {
      if (this.stopped) throw e;
      if (attempt >= snapshotRetries) throw e;
      return new Promise<void>((resolve) =>
        setTimeout(
          () => resolve(this.snapshotAttempt(refresh(), attempt + 1)),
          snapshotRetryDelay,
        ),
      );
    });
  }

  /// Liveness probe through `myfetch`, so `checkStatus` centralizes the
  /// 401 → login redirect; a 401 is terminal (it redirects). The probe
  /// hits the content-free `/api/user/ping` endpoint (204/401, no body,
  /// no DB work).
  private probe() {
    // The seam raises the toast on failure; the swallow only keeps the
    // probe's rejection from surfacing as an unhandled rejection.
    myfetch("/api/user/ping").catch(() => undefined);
  }

  stop() {
    this.stopped = true;
    this.es?.close();
    this.es = undefined;
    this.pending = [];
  }
}
