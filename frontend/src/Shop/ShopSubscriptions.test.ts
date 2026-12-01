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
import {
  FakeES,
  fakeStreamFactory,
  notif,
  resp,
  shopData,
  subData,
  summary,
  theStream,
} from "../test/helpers";
import ShopSubscriptions from "./ShopSubscriptions.svelte";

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
    startStream(() => {}, fakeStreamFactory);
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

    // A subscriber requests to join: the notification carries the shop id.
    fetchMock.mockResolvedValueOnce(resp([subData()]));
    theStream().fireMessage(
      JSON.stringify(
        summary({
          notifications: {
            "1": notif("1", "sub_request", { shop_id: 10 }),
          },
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
    startStream(() => {}, fakeStreamFactory);
    theStream().fireOpen();
    markHydrated();
    fetchMock.mockResolvedValueOnce(resp([subData()]));
    render(ShopSubscriptions, { shopId: 10 });
    await vi.advanceTimersByTimeAsync(0);
    flushSync();
    expect(fetchMock).toHaveBeenCalledTimes(1);

    // A subscriber cancels: the notification carries the shop id.
    fetchMock.mockResolvedValueOnce(resp([]));
    theStream().fireMessage(
      JSON.stringify(
        summary({
          notifications: {
            "1": notif("1", "sub_cancelled", { shop_id: 10 }),
          },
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
    startStream(() => {}, fakeStreamFactory);
    theStream().fireOpen();
    markHydrated();
    fetchMock.mockResolvedValueOnce(resp([]));
    render(ShopSubscriptions, { shopId: 10 });
    await vi.advanceTimersByTimeAsync(0);
    flushSync();
    expect(fetchMock).toHaveBeenCalledTimes(1);

    // A request for the owner's other shop: the notification's shop id does
    // not match this tab's shop, so it stays quiet (user story 8).
    theStream().fireMessage(
      JSON.stringify(
        summary({
          notifications: {
            "1": notif("1", "sub_request", { shop_id: 20 }),
          },
        }),
      ),
    );
    await vi.advanceTimersByTimeAsync(500);
    expect(fetchMock).toHaveBeenCalledTimes(1);
  });
});
