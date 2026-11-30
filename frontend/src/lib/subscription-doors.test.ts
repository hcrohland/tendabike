import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  loadSubscriptions,
  shopSubscriptions,
  subscriptions,
} from "./subscription";
import { shops, setShop } from "./shop.svelte";
import { markHydrated, resetHydrated, startStream, stopStream } from "./stream";
import { resp, summary } from "../test/helpers";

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

describe("loadSubscriptions", () => {
  beforeEach(() => {
    subscriptions.setMap([]);
    shops.setMap([]);
  });

  it("populates the shared collection from the per-user endpoint", async () => {
    const fetchMock = vi.fn().mockResolvedValue(resp([subData()]));
    vi.stubGlobal("fetch", fetchMock);
    await loadSubscriptions();
    expect(fetchMock.mock.calls[0][0]).toBe("/api/shop/subscriptions");
    expect(subscriptions["100"]).toBeDefined();
    expect(subscriptions["100"]!.status).toBe("pending");
    expect(subscriptions["100"]!.shop.name).toBe("Velo Shop");
  });

  it("folds the active subscriptions' shops into the shops collection", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn().mockResolvedValue(
        resp([
          subData({ id: 100, status: "active" }),
          subData({
            id: 101,
            shop_id: 11,
            status: "pending",
            shop: shopData({ id: 11, name: "Second Shop" }),
          }),
        ]),
      ),
    );
    await loadSubscriptions();
    expect(shops["10"]).toBeDefined();
    expect(shops["10"]!.name).toBe("Velo Shop");
    // The pending subscription's shop is not folded in.
    expect(shops["11"]).toBeUndefined();
  });
});

describe("shopSubscriptions", () => {
  it("returns the shop's subscription list from the shop-scoped endpoint", async () => {
    const fetchMock = vi
      .fn()
      .mockResolvedValue(
        resp([
          subData({ id: 100, status: "pending" }),
          subData({ id: 101, status: "active" }),
        ]),
      );
    vi.stubGlobal("fetch", fetchMock);
    const list = await shopSubscriptions(10);
    expect(fetchMock.mock.calls[0][0]).toBe("/api/shop/10/subscriptions");
    expect(list).toHaveLength(2);
    expect(list.map((s) => s.id)).toEqual([100, 101]);
    expect(list[0].status).toBe("pending");
    expect(list[0].shop.name).toBe("Velo Shop");
  });
});

/// The per-user collection's refresh trigger (ADR-0020): a `sub_response`
/// notification re-fetches it, debounced. The notification is
/// requester-scoped and carries no shop, so there is nothing to match.
describe("the sub_response door", () => {
  let fetchMock: ReturnType<typeof vi.fn>;

  beforeEach(() => {
    vi.useFakeTimers();
    FakeES.instances = [];
    subscriptions.setMap([]);
    shops.setMap([]);
    setShop(undefined);
    resetHydrated();
    fetchMock = vi.fn();
    fetchMock.mockResolvedValue(resp([subData()]));
    vi.stubGlobal("fetch", fetchMock);
  });

  afterEach(() => {
    stopStream();
    vi.clearAllTimers();
    vi.useRealTimers();
  });

  it("re-fetches the per-user collection, debounced, on a sub_response frame", async () => {
    startStream(() => {}, factory);
    theStream().fireOpen();
    markHydrated();
    // The frame carries the notification, not the subscription row.
    theStream().fireMessage(
      JSON.stringify(
        summary({ notifications: { "1": notif("1", "sub_response") } }),
      ),
    );
    expect(fetchMock).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(500);
    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(fetchMock.mock.calls[0][0]).toBe("/api/shop/subscriptions");
    expect(subscriptions["100"]).toBeDefined();
    expect(subscriptions["100"]!.status).toBe("pending");
  });

  it("coalesces a burst of sub_response frames into one re-fetch", async () => {
    startStream(() => {}, factory);
    theStream().fireOpen();
    markHydrated();
    theStream().fireMessage(
      JSON.stringify(
        summary({ notifications: { "1": notif("1", "sub_response") } }),
      ),
    );
    theStream().fireMessage(
      JSON.stringify(
        summary({ notifications: { "2": notif("2", "sub_response") } }),
      ),
    );
    await vi.advanceTimersByTimeAsync(500);
    expect(fetchMock).toHaveBeenCalledTimes(1);
  });

  it("ignores a frame whose notifications carry no sub_response", async () => {
    startStream(() => {}, factory);
    theStream().fireOpen();
    markHydrated();
    theStream().fireMessage(
      JSON.stringify(
        summary({ notifications: { "1": notif("1", "sub_request") } }),
      ),
    );
    await vi.advanceTimersByTimeAsync(500);
    expect(fetchMock).not.toHaveBeenCalled();
  });
});
