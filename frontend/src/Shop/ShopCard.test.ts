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
import {
  FakeES,
  expectFill,
  expectSurface,
  fakeStreamFactory,
  notif,
  resp,
  shopData,
  summary,
  theStream,
} from "../test/helpers";
import ShopCard from "./ShopCard.svelte";

const owner = {
  id: 1,
  firstname: "Max",
  name: "Mustermann",
  avatar: undefined,
};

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
    startStream(() => {}, fakeStreamFactory);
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

    // A subscriber registers a part into the shop: the notification carries
    // the shop id.
    fetchMock.mockResolvedValueOnce(resp([1, 2, 3]));
    theStream().fireMessage(
      JSON.stringify(
        summary({
          notifications: {
            "1": notif("1", "part_registered", { shop_id: 10 }),
          },
        }),
      ),
    );
    await vi.advanceTimersByTimeAsync(500);
    expect(fetchMock).toHaveBeenCalledTimes(2);
    flushSync();
    expect(screen.getByText("3")).toBeTruthy();
  });

  it("re-fetches the parts count on a part_unregistered frame for the shop it shows", async () => {
    startStream(() => {}, fakeStreamFactory);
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

    // A part is unregistered from the shop: the notification carries the
    // shop id.
    fetchMock.mockResolvedValueOnce(resp([1]));
    theStream().fireMessage(
      JSON.stringify(
        summary({
          notifications: {
            "1": notif("1", "part_unregistered", { shop_id: 10 }),
          },
        }),
      ),
    );
    await vi.advanceTimersByTimeAsync(500);
    expect(fetchMock).toHaveBeenCalledTimes(2);
    flushSync();
    expect(screen.getByText("1")).toBeTruthy();
  });

  it("does not re-fetch when the frame's shop is not the shop it shows", async () => {
    startStream(() => {}, fakeStreamFactory);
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

    // A part registered into the owner's other shop: the notification's shop
    // id does not match this card's shop, so it stays quiet.
    theStream().fireMessage(
      JSON.stringify(
        summary({
          notifications: {
            "1": notif("1", "part_registered", { shop_id: 20 }),
          },
        }),
      ),
    );
    await vi.advanceTimersByTimeAsync(500);
    expect(fetchMock).toHaveBeenCalledTimes(1);
  });

  it("shows an Enter button on an owned shop card", () => {
    render(ShopCard, {
      shop: new Shop(shopData()),
      users: { 1: owner },
      isOwner: true,
    });
    expect(
      screen.getByRole("button", { name: /enter velo shop/i }),
    ).toBeTruthy();
  });

  it("does not show an Enter button on a non-owned shop card", () => {
    render(ShopCard, {
      shop: new Shop(shopData()),
      users: { 1: owner },
      isOwner: false,
    });
    expect(screen.queryByRole("button", { name: /enter/i })).toBeNull();
  });
});
