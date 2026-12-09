import { describe, expect, it, vi, beforeEach, afterEach } from "vitest";
import { render } from "@testing-library/svelte";
import { flushSync } from "svelte";
import {
  markHydrated,
  onFrame,
  onNotification,
  resetHydrated,
  startStream,
  stopStream,
} from "./stream";
import { parts } from "./part";
import { stateValues } from "./mapable.svelte";
import { setUser, getUser, type Summary } from "./user.svelte";
import { Shop, setShop } from "./shop.svelte";
import { clearToasts, toastsDoor } from "./notification.svelte";
import {
  FakeES,
  fakeStreamFactory,
  notif,
  resp,
  summary,
  summaryContent,
  theStream,
} from "../test/helpers";
import StreamHarness from "../test/StreamHarness.svelte";

describe("stream", () => {
  let fetchMock: ReturnType<typeof vi.fn>;

  beforeEach(() => {
    FakeES.instances = [];
    parts.setMap([]);
    setUser(undefined);
    setShop(undefined);
    resetHydrated();
    fetchMock = vi.fn();
    fetchMock.mockResolvedValue(resp({ user: {}, summary: summary() }));
    vi.stubGlobal("fetch", fetchMock);
  });

  afterEach(() => {
    stopStream();
  });

  it("opens the stream on /api/user/stream", () => {
    startStream(() => {}, fakeStreamFactory);
    expect(FakeES.instances).toHaveLength(1);
    expect(theStream().url).toBe("/api/user/stream");
  });

  it("the first open does not snapshot (the session init's snapshot is parallel with the connect)", () => {
    fetchMock.mockResolvedValue(resp(summaryContent()));
    startStream(() => {}, fakeStreamFactory);
    theStream().fireOpen();
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it("a reconnect re-runs the snapshot fetch", async () => {
    fetchMock.mockResolvedValue(resp({ user: {}, summary: summaryContent() }));
    let seen: Promise<void> | undefined;
    startStream((p) => (seen = p), fakeStreamFactory);
    theStream().fireOpen();
    theStream().fireError();
    theStream().fireOpen();
    await vi.waitFor(() => expect(seen).toBeInstanceOf(Promise));
    await seen!;
    expect(fetchMock.mock.calls[0][0]).toBe("/api/user");
    expect(parts[1]).toBeDefined();
  });

  it("retries the catch-up snapshot on failure, at the native reconnect cadence", async () => {
    vi.useFakeTimers();
    try {
      fetchMock
        .mockRejectedValueOnce(new Error("network"))
        .mockResolvedValueOnce(resp({ user: {}, summary: summaryContent() }));
      let seen: Promise<void> | undefined;
      startStream((p) => (seen = p), fakeStreamFactory);
      theStream().fireOpen();
      theStream().fireError();
      theStream().fireOpen();
      expect(fetchMock).toHaveBeenCalledTimes(1);
      // No retry before the ~3s spacing (the native EventSource cadence).
      await vi.advanceTimersByTimeAsync(2999);
      expect(fetchMock).toHaveBeenCalledTimes(1);
      await vi.advanceTimersByTimeAsync(1);
      expect(fetchMock).toHaveBeenCalledTimes(2);
      await seen!;
      expect(parts[1]).toBeDefined();
    } finally {
      vi.useRealTimers();
    }
  });

  it("a snapshot that keeps failing rejects after the bounded retries", async () => {
    vi.useFakeTimers();
    try {
      fetchMock.mockRejectedValue(new Error("network"));
      let seen: Promise<void> | undefined;
      startStream((p) => (seen = p), fakeStreamFactory);
      theStream().fireOpen();
      theStream().fireError();
      theStream().fireOpen();
      // Expect the rejection up front, so the promise is handled before the
      // advances run it out (a late-attached handler is an unhandled
      // rejection to Node, which fails the suite).
      const expectation = expect(seen!).rejects.toThrow();
      await vi.advanceTimersByTimeAsync(3000);
      await vi.advanceTimersByTimeAsync(3000);
      // First attempt + two retries, then the promise gives up.
      expect(fetchMock).toHaveBeenCalledTimes(3);
      await expectation;
    } finally {
      vi.useRealTimers();
    }
  });

  it("passes each reconnect snapshot to onSnapshot", async () => {
    fetchMock.mockResolvedValue(resp({ user: {}, summary: summaryContent() }));
    let seen: Promise<void> | undefined;
    startStream((p) => (seen = p), fakeStreamFactory);
    theStream().fireOpen();
    expect(seen).toBeUndefined();
    theStream().fireError();
    theStream().fireOpen();
    expect(seen).toBeInstanceOf(Promise);
    await seen!;
    expect(parts[1]).toBeDefined();
  });

  it("buffers frames until the initial hydration, then flushes them in order", () => {
    startStream(() => {}, fakeStreamFactory);
    theStream().fireOpen();
    theStream().fireMessage(
      JSON.stringify(
        summary({ parts: { "7": { id: 7, name: "First Frame" } } }),
      ),
    );
    theStream().fireMessage(
      JSON.stringify(
        summary({ parts: { "7": { id: 7, name: "Second Frame" } } }),
      ),
    );
    expect(parts[7]).toBeUndefined();
    markHydrated();
    expect(parts[7]).toBeDefined();
    expect(parts[7].name).toBe("Second Frame");
  });

  it("merges each stream frame via updateSummary once hydrated", () => {
    startStream(() => {}, fakeStreamFactory);
    theStream().fireOpen();
    markHydrated();
    theStream().fireMessage(
      JSON.stringify(
        summary({ parts: { "7": { id: 7, name: "Frame Part" } } }),
      ),
    );
    expect(parts[7]).toBeDefined();
    expect(parts[7].name).toBe("Frame Part");
  });

  it("applies a frame when markHydrated runs before startStream (the Header effect order)", () => {
    // Mirror Header.svelte's $effect: markHydrated() is called before
    // startStream(), so it is a no-op (no active stream yet); the new stream
    // must still end up hydrated, or its frames are buffered forever.
    markHydrated();
    startStream(() => {}, fakeStreamFactory);
    theStream().fireOpen();
    theStream().fireMessage(
      JSON.stringify(
        summary({ parts: { "7": { id: 7, name: "Frame Part" } } }),
      ),
    );
    expect(parts[7]).toBeDefined();
    expect(parts[7].name).toBe("Frame Part");
  });

  it("a tombstone frame deletes the row it names", () => {
    parts.setMap([summaryContent().parts["1"]]);
    startStream(() => {}, fakeStreamFactory);
    theStream().fireOpen();
    markHydrated();
    theStream().fireMessage(JSON.stringify(summary({ parts: { "1": null } })));
    expect(parts[1]).toBeUndefined();
    expect(stateValues(parts)).toHaveLength(0);
  });

  it("after 5 consecutive failed opens, probes liveness with GET /api/user/ping", async () => {
    fetchMock.mockResolvedValue(resp(null, 204, true, "No Content"));
    startStream(() => {}, fakeStreamFactory);
    for (let i = 0; i < 4; i++) theStream().fireError();
    expect(fetchMock).not.toHaveBeenCalledWith("/api/user/ping", undefined);
    theStream().fireError();
    await vi.waitFor(() =>
      expect(fetchMock).toHaveBeenCalledWith("/api/user/ping", undefined),
    );
  });

  it("a successful open resets the failed-open counter", async () => {
    fetchMock.mockResolvedValue(resp({ user: {}, summary: summaryContent() }));
    startStream(() => {}, fakeStreamFactory);
    for (let i = 0; i < 4; i++) theStream().fireError();
    theStream().fireOpen();
    // The open reset the counter, so four more errors stay under the
    // probe threshold (the probe fires synchronously on the 5th).
    for (let i = 0; i < 4; i++) theStream().fireError();
    expect(fetchMock).not.toHaveBeenCalledWith("/api/user/ping", undefined);
  });

  it("a 401 probe clears the user and raises a toast", async () => {
    setUser({
      id: 1,
      firstname: "Max",
      name: "Mustermann",
      avatar: undefined,
      is_admin: false,
      provider: "strava",
    });
    fetchMock.mockResolvedValue(resp("Unauthorized", 401, false, ""));
    startStream(() => {}, fakeStreamFactory);
    for (let i = 0; i < 5; i++) theStream().fireError();
    await vi.waitFor(() => expect(getUser()).toBeUndefined());
  });

  it("a network-level probe failure toasts exactly once — the seam owns the toast", async () => {
    clearToasts();
    // A network failure rejects the seam's fetch with a TypeError — an
    // Error, so a probing catch that toasts Errors would double the toast.
    fetchMock.mockRejectedValue(new TypeError("Failed to fetch"));
    startStream(() => {}, fakeStreamFactory);
    for (let i = 0; i < 5; i++) theStream().fireError();
    await vi.waitFor(() =>
      expect(fetchMock).toHaveBeenCalledWith("/api/user/ping", undefined),
    );
    // Let the probe's rejection chain run to completion (a macrotask flushes
    // every pending microtask), then count.
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(toastsDoor()).toHaveLength(1);
    expect(toastsDoor()[0].message).toBe("Failed to fetch");
  });

  it("stopStream closes the source and ignores later events", () => {
    startStream(() => {}, fakeStreamFactory);
    stopStream();
    expect(theStream().closed).toBe(true);
    theStream().fireMessage(
      JSON.stringify(summary({ parts: { "9": { id: 9, name: "Late" } } })),
    );
    expect(parts[9]).toBeUndefined();
  });

  it("the reconnect snapshot mirrors the manual refresh shop scope", async () => {
    fetchMock.mockResolvedValue(resp({ user: {}, summary: summaryContent() }));
    setShop(new Shop({ id: 10, name: "S" }));
    startStream(() => {}, fakeStreamFactory);
    theStream().fireOpen();
    theStream().fireError();
    theStream().fireOpen();
    // The shop scope rides the `X-Active-Shop` header (ADR-0009), not a
    // `?shop=` query.
    await vi.waitFor(() =>
      expect(fetchMock).toHaveBeenCalledWith("/api/user", {
        headers: { "X-Active-Shop": "10" },
      }),
    );
  });
});

/// The stream's open/close cycle is driven by a reactive effect (Header's in
/// the app; `StreamHarness` mirrors it in the suite). These tests exercise
/// that effect: the stream is reactive to `getShop()`, one stream at a time.
describe("stream: reactive to shop state", () => {
  let fetchMock: ReturnType<typeof vi.fn>;

  function testUser() {
    return {
      id: 1,
      firstname: "Max",
      name: "Mustermann",
      avatar: undefined,
      is_admin: false,
      provider: "strava" as const,
    };
  }

  beforeEach(() => {
    FakeES.instances = [];
    parts.setMap([]);
    setUser(undefined);
    setShop(undefined);
    resetHydrated();
    fetchMock = vi.fn();
    fetchMock.mockResolvedValue(resp({ user: {}, summary: summary() }));
    vi.stubGlobal("fetch", fetchMock);
  });

  afterEach(() => {
    stopStream();
  });

  it("opens the personal stream for an authenticated user with no shop", () => {
    setUser(testUser());
    render(StreamHarness, {
      promise: Promise.resolve(),
      factory: fakeStreamFactory,
    });
    flushSync();
    expect(FakeES.instances).toHaveLength(1);
    expect(theStream().url).toBe("/api/user/stream");
  });

  it("never opens a stream for an anonymous session", () => {
    render(StreamHarness, {
      promise: Promise.resolve(),
      factory: fakeStreamFactory,
    });
    flushSync();
    expect(FakeES.instances).toHaveLength(0);
  });

  it("switches to the shop stream URL when the current shop is set", () => {
    setUser(testUser());
    render(StreamHarness, {
      promise: Promise.resolve(),
      factory: fakeStreamFactory,
    });
    flushSync();
    const personal = theStream();
    expect(personal.url).toBe("/api/user/stream");

    setShop(new Shop({ id: 10, name: "Velo" }));
    flushSync();
    expect(theStream().url).toBe("/api/user/stream?shop=10");
    // The old personal source is closed the moment the shop source opens.
    expect(personal.closed).toBe(true);
    expect(FakeES.instances).toHaveLength(2);
  });

  it("switches back to the personal stream URL when the shop is cleared", () => {
    setUser(testUser());
    setShop(new Shop({ id: 10, name: "Velo" }));
    render(StreamHarness, {
      promise: Promise.resolve(),
      factory: fakeStreamFactory,
    });
    flushSync();
    const shopStream = theStream();
    expect(shopStream.url).toBe("/api/user/stream?shop=10");

    setShop(undefined);
    flushSync();
    expect(theStream().url).toBe("/api/user/stream");
    expect(shopStream.closed).toBe(true);
    expect(FakeES.instances).toHaveLength(2);
  });

  it("feeds shop stream frames into the same updateSummary merge", () => {
    setUser(testUser());
    setShop(new Shop({ id: 10, name: "Velo" }));
    render(StreamHarness, {
      promise: Promise.resolve(),
      factory: fakeStreamFactory,
    });
    flushSync();
    markHydrated();
    theStream().fireMessage(
      JSON.stringify(summary({ parts: { "7": { id: 7, name: "Shop Part" } } })),
    );
    expect(parts[7]).toBeDefined();
    expect(parts[7].name).toBe("Shop Part");
  });
});

/// The frame-listener registry: the stream's frame handler invokes every
/// registered listener with each `Summary` frame. The general seam the
/// non-Summary refresh doors build on (ADR-0020).
describe("stream: frame listeners", () => {
  let fetchMock: ReturnType<typeof vi.fn>;
  let unregisters: Array<() => void> = [];

  beforeEach(() => {
    FakeES.instances = [];
    parts.setMap([]);
    setUser(undefined);
    setShop(undefined);
    resetHydrated();
    unregisters = [];
    fetchMock = vi.fn();
    fetchMock.mockResolvedValue(resp({ user: {}, summary: summary() }));
    vi.stubGlobal("fetch", fetchMock);
  });

  afterEach(() => {
    stopStream();
    for (const off of unregisters.splice(0)) off();
  });

  function register(listener: (frame: Summary) => void) {
    unregisters.push(onFrame(listener));
  }

  it("invokes a registered listener with each frame the stream applies", () => {
    startStream(() => {}, fakeStreamFactory);
    theStream().fireOpen();
    markHydrated();
    const seen: Summary[] = [];
    register((frame) => seen.push(frame));
    const frame = summary({ parts: { "7": { id: 7, name: "Framed" } } });
    theStream().fireMessage(JSON.stringify(frame));
    expect(seen).toEqual([frame]);
  });

  it("invokes every registered listener with the same frame", () => {
    startStream(() => {}, fakeStreamFactory);
    theStream().fireOpen();
    markHydrated();
    const seen1: Summary[] = [];
    const seen2: Summary[] = [];
    register((frame) => seen1.push(frame));
    register((frame) => seen2.push(frame));
    const frame = summary({});
    theStream().fireMessage(JSON.stringify(frame));
    expect(seen1).toEqual([frame]);
    expect(seen2).toEqual([frame]);
  });

  it("the unsubscribe function stops the listener", () => {
    startStream(() => {}, fakeStreamFactory);
    theStream().fireOpen();
    markHydrated();
    const seen: Summary[] = [];
    const off = onFrame((frame) => seen.push(frame));
    theStream().fireMessage(JSON.stringify(summary({})));
    expect(seen).toHaveLength(1);
    off();
    theStream().fireMessage(JSON.stringify(summary({})));
    expect(seen).toHaveLength(1);
  });

  it("a listener receives the frames the flush applies after hydration", () => {
    // A change that lands while the initial snapshot is in flight must not
    // be lost to the refresh doors: the buffered frame is a frame, and the
    // flush applies it through the same handler.
    startStream(() => {}, fakeStreamFactory);
    theStream().fireOpen();
    const seen: Summary[] = [];
    register((frame) => seen.push(frame));
    const frame = summary({
      notifications: {
        "1": {
          id: "1",
          kind: "sub_response",
          data: { subscription_id: 1 },
        },
      },
    });
    theStream().fireMessage(JSON.stringify(frame));
    expect(seen).toHaveLength(0);
    markHydrated();
    expect(seen).toEqual([frame]);
  });
});

/// The shared door helper (ADR-0020): built on the frame-listener registry,
/// it filters frames by the caller-named notification kinds, coalesces a
/// burst of matching frames into one debounced callback, and passes the
/// trailing frame to it so the caller can read the frame's `Shop` for
/// scoping.
describe("stream: shared door helper (onNotification)", () => {
  let fetchMock: ReturnType<typeof vi.fn>;
  let unregisters: Array<() => void> = [];

  beforeEach(() => {
    vi.useFakeTimers();
    FakeES.instances = [];
    parts.setMap([]);
    setUser(undefined);
    setShop(undefined);
    resetHydrated();
    unregisters = [];
    fetchMock = vi.fn();
    fetchMock.mockResolvedValue(resp({ user: {}, summary: summary() }));
    vi.stubGlobal("fetch", fetchMock);
  });

  afterEach(() => {
    stopStream();
    for (const off of unregisters.splice(0)) off();
    vi.useRealTimers();
  });

  function fireFrame(frame: Summary) {
    theStream().fireMessage(JSON.stringify(frame));
  }

  it("fires the callback, debounced, with a frame carrying a wanted notification kind", () => {
    startStream(() => {}, fakeStreamFactory);
    theStream().fireOpen();
    markHydrated();
    const cb = vi.fn();
    unregisters.push(onNotification(["sub_response"], cb));
    const frame = summary({
      notifications: {
        "1": notif("1", "sub_response", {}, { lifecycle: "transient" }),
      },
    });
    fireFrame(frame);
    // Not before the debounce window elapses.
    expect(cb).not.toHaveBeenCalled();
    vi.advanceTimersByTime(500);
    expect(cb).toHaveBeenCalledTimes(1);
    expect(cb).toHaveBeenCalledWith(frame);
  });

  it("ignores a frame whose notifications carry no wanted kind", () => {
    startStream(() => {}, fakeStreamFactory);
    theStream().fireOpen();
    markHydrated();
    const cb = vi.fn();
    unregisters.push(onNotification(["sub_response"], cb));
    fireFrame(
      summary({
        notifications: {
          "1": notif("1", "sub_request", {}, { lifecycle: "transient" }),
          "2": notif("2", "part_registered", {}, { lifecycle: "transient" }),
        },
      }),
    );
    vi.advanceTimersByTime(500);
    expect(cb).not.toHaveBeenCalled();
  });

  it("ignores a frame carrying only a notification tombstone", () => {
    startStream(() => {}, fakeStreamFactory);
    theStream().fireOpen();
    markHydrated();
    const cb = vi.fn();
    unregisters.push(onNotification(["sub_response"], cb));
    fireFrame(summary({ notifications: { "1": null } }));
    vi.advanceTimersByTime(500);
    expect(cb).not.toHaveBeenCalled();
  });

  it("coalesces a burst of matching frames into one callback, with the trailing frame", () => {
    startStream(() => {}, fakeStreamFactory);
    theStream().fireOpen();
    markHydrated();
    const cb = vi.fn();
    unregisters.push(onNotification(["sub_request", "sub_cancelled"], cb));
    // A burst: approving several requests at once lands as separate frames.
    const first = summary({
      notifications: {
        "1": notif("1", "sub_request", {}, { lifecycle: "transient" }),
      },
      shops: { "10": { id: 10, name: "S" } },
    });
    const trailing = summary({
      notifications: {
        "3": notif("3", "sub_cancelled", {}, { lifecycle: "transient" }),
      },
      shops: { "10": { id: 10, name: "S" } },
    });
    fireFrame(first);
    fireFrame(trailing);
    // One callback per burst, not one per frame — and it carries the
    // trailing frame, the state the caller scopes its re-fetch on.
    vi.advanceTimersByTime(500);
    expect(cb).toHaveBeenCalledTimes(1);
    expect(cb).toHaveBeenCalledWith(trailing);
  });

  it("frames apart by more than the debounce window fire one callback each", () => {
    startStream(() => {}, fakeStreamFactory);
    theStream().fireOpen();
    markHydrated();
    const cb = vi.fn();
    unregisters.push(onNotification(["sub_response"], cb));
    fireFrame(
      summary({
        notifications: {
          "1": notif("1", "sub_response", {}, { lifecycle: "transient" }),
        },
      }),
    );
    vi.advanceTimersByTime(500);
    expect(cb).toHaveBeenCalledTimes(1);
    fireFrame(
      summary({
        notifications: {
          "2": notif("2", "sub_response", {}, { lifecycle: "transient" }),
        },
      }),
    );
    vi.advanceTimersByTime(500);
    expect(cb).toHaveBeenCalledTimes(2);
  });

  it("the unsubscribe cancels a pending burst and stops listening", () => {
    startStream(() => {}, fakeStreamFactory);
    theStream().fireOpen();
    markHydrated();
    const cb = vi.fn();
    const off = onNotification(["sub_response"], cb);
    fireFrame(
      summary({
        notifications: {
          "1": notif("1", "sub_response", {}, { lifecycle: "transient" }),
        },
      }),
    );
    off();
    // The pending burst is cancelled, and later frames no longer reach it.
    vi.advanceTimersByTime(500);
    expect(cb).not.toHaveBeenCalled();
    fireFrame(
      summary({
        notifications: {
          "2": notif("2", "sub_response", {}, { lifecycle: "transient" }),
        },
      }),
    );
    vi.advanceTimersByTime(500);
    expect(cb).not.toHaveBeenCalled();
  });
});
