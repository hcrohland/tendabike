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
import { resp, summary } from "../test/helpers";
import ShopSubscriptions from "./ShopSubscriptions.svelte";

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
    owner: 1,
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
    user_id: 5,
    status: "pending",
    created_at: "2023-01-01T00:00:00Z",
    updated_at: "2023-01-02T00:00:00Z",
    shop: shopData(),
    owner: { id: 1, firstname: "Max", name: "Max Mustermann" },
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

describe("ShopSubscriptions", () => {
  let fetchMock: ReturnType<typeof vi.fn>;

  beforeEach(() => {
    vi.useFakeTimers();
    FakeES.instances = [];
    subscriptions.setMap([]);
    // The shop the view shows is in the owner's own Summary.
    shops.setMap([shopData()]);
    setShop(undefined);
    resetHydrated();
    fetchMock = vi.fn().mockResolvedValue(resp([]));
    vi.stubGlobal("fetch", fetchMock);
  });

  afterEach(() => {
    stopStream();
    vi.clearAllTimers();
    vi.useRealTimers();
  });

  it("loads the shop's subscriptions on mount", async () => {
    fetchMock.mockResolvedValueOnce(resp([subData()]));
    render(ShopSubscriptions, { shopId: 10 });
    await vi.advanceTimersByTimeAsync(0);
    flushSync();
    expect(screen.getByText("Velo Shop")).toBeTruthy();
    expect(screen.getByText("Pending")).toBeTruthy();
  });

  it("re-fetches, debounced, when the frame's shop matches the shop it is showing", async () => {
    startStream(() => {}, factory);
    theStream().fireOpen();
    markHydrated();
    // The known initial state: no pending requests.
    fetchMock.mockResolvedValueOnce(resp([]));
    render(ShopSubscriptions, { shopId: 10 });
    await vi.advanceTimersByTimeAsync(0);
    flushSync();
    expect(
      screen.getByText("No pending subscription requests for this shop."),
    ).toBeTruthy();

    // A subscriber requests to join: the frame carries the notification and
    // the affected shop, not the subscription row.
    fetchMock.mockResolvedValueOnce(resp([subData()]));
    theStream().fireMessage(
      JSON.stringify(
        summary({
          notifications: { "1": notif("1", "sub_request") },
          shops: { "10": shopData() },
        }),
      ),
    );
    await vi.advanceTimersByTimeAsync(500);
    flushSync();
    expect(screen.getByText("Velo Shop")).toBeTruthy();
    expect(
      screen.queryByText("No pending subscription requests for this shop."),
    ).toBeNull();
  });

  it("re-fetches on a sub_cancelled frame for the shop it is showing", async () => {
    startStream(() => {}, factory);
    theStream().fireOpen();
    markHydrated();
    fetchMock.mockResolvedValueOnce(resp([subData()]));
    render(ShopSubscriptions, { shopId: 10 });
    await vi.advanceTimersByTimeAsync(0);
    flushSync();
    expect(fetchMock).toHaveBeenCalledTimes(1);

    // A subscriber cancels.
    fetchMock.mockResolvedValueOnce(resp([]));
    theStream().fireMessage(
      JSON.stringify(
        summary({
          notifications: { "1": notif("1", "sub_cancelled") },
          shops: { "10": shopData() },
        }),
      ),
    );
    await vi.advanceTimersByTimeAsync(500);
    expect(fetchMock).toHaveBeenCalledTimes(2);
    flushSync();
    expect(
      screen.getByText("No pending subscription requests for this shop."),
    ).toBeTruthy();
  });

  it("does not re-fetch when the frame's shop is not the shop it is showing", async () => {
    startStream(() => {}, factory);
    theStream().fireOpen();
    markHydrated();
    fetchMock.mockResolvedValueOnce(resp([]));
    render(ShopSubscriptions, { shopId: 10 });
    await vi.advanceTimersByTimeAsync(0);
    flushSync();
    expect(fetchMock).toHaveBeenCalledTimes(1);

    // A request for the owner's other shop: this tab stays quiet (user
    // story 8).
    theStream().fireMessage(
      JSON.stringify(
        summary({
          notifications: { "1": notif("1", "sub_request") },
          shops: { "20": shopData({ id: 20, name: "Other Shop" }) },
        }),
      ),
    );
    await vi.advanceTimersByTimeAsync(500);
    expect(fetchMock).toHaveBeenCalledTimes(1);
  });
});
