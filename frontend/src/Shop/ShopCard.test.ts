import { render, screen } from "@testing-library/svelte";
import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  markHydrated,
  resetHydrated,
  startStream,
  stopStream,
} from "../lib/stream";
import { Shop, shops, setShop } from "../lib/shop.svelte";
import { expectFill, expectSurface, resp, summary } from "../test/helpers";
import ShopCard from "./ShopCard.svelte";

/// A stand-in for the native EventSource, which jsdom does not implement.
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

const owner = {
  id: 1,
  firstname: "Max",
  name: "Mustermann",
  avatar: undefined,
};

function shopData(overrides: Partial<any> = {}): any {
  return {
    id: 10,
    owner: 1,
    name: "Velo Shop",
    description: "Local shop",
    auto_approve: true,
    created_at: "2023-01-01T00:00:00Z",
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

describe("ShopCard", () => {
  let fetchMock: ReturnType<typeof vi.fn>;

  beforeEach(() => {
    vi.useFakeTimers();
    FakeES.instances = [];
    shops.setMap([]);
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

  it("renders the card's secondary surface and its chips with the uniform fill", () => {
    const { container } = render(ShopCard, {
      shop: new Shop(shopData()),
      users: { 1: owner },
      isOwner: true,
    });
    expectSurface(container.querySelector(".rounded-lg"), "secondary");
    expectFill(screen.getByText("Owner"));
  });

  it("re-fetches the parts count, debounced, on a part_registered frame for the shop it shows", async () => {
    startStream(() => {}, factory);
    theStream().fireOpen();
    markHydrated();
    shops.setMap([shopData()]);
    // The known initial state: no parts.
    fetchMock.mockResolvedValueOnce(resp([]));
    render(ShopCard, {
      shop: new Shop(shopData()),
      users: { 1: owner },
      isOwner: true,
    });
    await vi.advanceTimersByTimeAsync(0);
    flushSync();
    expect(fetchMock).toHaveBeenCalledTimes(1);

    // A subscriber registers a part into the shop: the frame carries the
    // notification and the affected shop.
    fetchMock.mockResolvedValueOnce(resp([1, 2, 3]));
    theStream().fireMessage(
      JSON.stringify(
        summary({
          notifications: { "1": notif("1", "part_registered") },
          shops: { "10": shopData() },
        }),
      ),
    );
    await vi.advanceTimersByTimeAsync(500);
    expect(fetchMock).toHaveBeenCalledTimes(2);
    flushSync();
    expect(screen.getByText("3")).toBeTruthy();
  });

  it("re-fetches the parts count on a part_unregistered frame for the shop it shows", async () => {
    startStream(() => {}, factory);
    theStream().fireOpen();
    markHydrated();
    shops.setMap([shopData()]);
    fetchMock.mockResolvedValueOnce(resp([1, 2]));
    render(ShopCard, {
      shop: new Shop(shopData()),
      users: { 1: owner },
      isOwner: true,
    });
    await vi.advanceTimersByTimeAsync(0);
    flushSync();
    expect(fetchMock).toHaveBeenCalledTimes(1);
    flushSync();
    expect(screen.getByText("2")).toBeTruthy();

    // A part is unregistered from the shop.
    fetchMock.mockResolvedValueOnce(resp([1]));
    theStream().fireMessage(
      JSON.stringify(
        summary({
          notifications: { "1": notif("1", "part_unregistered") },
          shops: { "10": shopData() },
        }),
      ),
    );
    await vi.advanceTimersByTimeAsync(500);
    expect(fetchMock).toHaveBeenCalledTimes(2);
    flushSync();
    expect(screen.getByText("1")).toBeTruthy();
  });

  it("does not re-fetch when the frame's shop is not the shop it shows", async () => {
    startStream(() => {}, factory);
    theStream().fireOpen();
    markHydrated();
    shops.setMap([shopData()]);
    fetchMock.mockResolvedValueOnce(resp([]));
    render(ShopCard, {
      shop: new Shop(shopData()),
      users: { 1: owner },
      isOwner: true,
    });
    await vi.advanceTimersByTimeAsync(0);
    flushSync();
    expect(fetchMock).toHaveBeenCalledTimes(1);

    // A part registered into the owner's other shop: this card stays quiet.
    theStream().fireMessage(
      JSON.stringify(
        summary({
          notifications: { "1": notif("1", "part_registered") },
          shops: { "20": shopData({ id: 20, name: "Other Shop" }) },
        }),
      ),
    );
    await vi.advanceTimersByTimeAsync(500);
    expect(fetchMock).toHaveBeenCalledTimes(1);
  });
});
