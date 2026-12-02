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
import {
  FakeES,
  fakeStreamFactory,
  notif,
  resp,
  subData,
  summary,
  theStream,
} from "../test/helpers";
import Subscriptions from "./Subscriptions.svelte";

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
    expect(screen.getByText("Enter Velo Shop")).toBeTruthy();
  });

  it("updates the view when a sub_response frame arrives (the owner's approval)", async () => {
    startStream(() => {}, fakeStreamFactory);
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
    expect(screen.getByText("Enter Velo Shop")).toBeTruthy();
    expect(screen.queryByText("Pending")).toBeNull();
  });
});
