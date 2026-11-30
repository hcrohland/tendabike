import { render, screen } from "@testing-library/svelte";
import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  markHydrated,
  resetHydrated,
  startStream,
  stopStream,
} from "../lib/stream";
import { subscriptions } from "../lib/subscription";
import { shops, setShop } from "../lib/shop.svelte";
import { parts } from "../lib/part";
import { getTypes } from "../lib/types.svelte";
import { resp, summary } from "../test/helpers";
import Subscriptions from "./Subscriptions.svelte";

/// A stand-in for the native EventSource, which jsdom does not implement.
/// The stream module takes an injectable factory, so the suite drives the
/// lifecycle (open/message) directly (the same harness as stream.test.ts).
class FakeES {
  static instances: FakeES[] = [];
  onopen: (() => void) | null = null;
  onmessage: ((e: { data: string }) => void) | null = null;
  onerror: (() => void) | null = null;
  closed = false;
  constructor(public url: string) {
    FakeES.instances.push(this);
  }
  close() {
    this.closed = true;
  }
  fireOpen() {
    this.onopen?.();
  }
  fireMessage(data: string) {
    this.onmessage?.({ data });
  }
}

const factory = (url: string) => new FakeES(url);

function theStream() {
  return FakeES.instances[FakeES.instances.length - 1];
}

function shopData(overrides: Partial<any> = {}): any {
  return {
    id: 10,
    owner: 2,
    name: "Velo Shop",
    description: "",
    auto_approve: false,
    created_at: "2023-01-01T00:00:00Z",
    ...overrides,
  };
}

function subData(overrides: Partial<any> = {}): any {
  return {
    id: 100,
    shop_id: 10,
    user_id: 1,
    status: "pending",
    created_at: "2023-01-01T00:00:00Z",
    updated_at: "2023-01-02T00:00:00Z",
    shop: shopData(),
    owner: { id: 2, firstname: "Ann", name: "Ann Velo" },
    ...overrides,
  };
}

function notif(id: string, kind: string) {
  return {
    id,
    recipient: 1,
    lifecycle: "persistent",
    kind,
    subject: null,
    state: "new",
    created_at: "2026-01-01T00:00:00Z",
  };
}

describe("Subscriptions", () => {
  let fetchMock: ReturnType<typeof vi.fn>;

  beforeEach(async () => {
    vi.useFakeTimers();
    FakeES.instances = [];
    subscriptions.setMap([]);
    shops.setMap([]);
    parts.setMap([]);
    setShop(undefined);
    resetHydrated();
    fetchMock = vi.fn((url: string) => {
      if (url.includes("/api/types/part")) {
        return Promise.resolve(
          resp([{ id: 1, name: "Bike", main: 1, hooks: [1], order: 1 }]),
        );
      }
      if (url.includes("/api/types/activity")) {
        return Promise.resolve(resp([]));
      }
      return Promise.resolve(resp([]));
    });
    vi.stubGlobal("fetch", fetchMock);
    await getTypes();
  });

  afterEach(() => {
    stopStream();
    vi.clearAllTimers();
    vi.useRealTimers();
  });

  it("loads the per-user subscriptions on mount", async () => {
    fetchMock.mockResolvedValueOnce(resp([subData({ status: "active" })]));
    render(Subscriptions, {});
    await vi.advanceTimersByTimeAsync(0);
    flushSync();
    expect(screen.getByText("Velo Shop")).toBeTruthy();
    expect(screen.getByText("Active")).toBeTruthy();
  });

  it("updates the view when a sub_response frame arrives (the owner's approval)", async () => {
    startStream(() => {}, factory);
    theStream().fireOpen();
    markHydrated();
    // The known initial state: a pending request.
    fetchMock.mockResolvedValueOnce(resp([subData({ status: "pending" })]));
    render(Subscriptions, {});
    await vi.advanceTimersByTimeAsync(0);
    flushSync();
    expect(screen.getByText("Pending")).toBeTruthy();

    // The owner approves: the frame carries the notification, not the row.
    fetchMock.mockResolvedValueOnce(resp([subData({ status: "active" })]));
    theStream().fireMessage(
      JSON.stringify(
        summary({ notifications: { "1": notif("1", "sub_response") } }),
      ),
    );
    // The refresh is debounced; the view keeps its old data in the meantime.
    await vi.advanceTimersByTimeAsync(500);
    flushSync();
    expect(screen.getByText("Active")).toBeTruthy();
    expect(screen.queryByText("Pending")).toBeNull();
  });
});
