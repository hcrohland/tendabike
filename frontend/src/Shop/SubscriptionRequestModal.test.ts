import { fireEvent, render, screen } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import { Shop, shops } from "../lib/shop.svelte";
import { subscriptions } from "../lib/subscription";
import { stateValues } from "../lib/mapable.svelte";
import { setUser } from "../lib/user.svelte";
import { resp, shopData, subData } from "../test/helpers";
import SubscriptionRequestModal, {
  requestSubscription,
} from "./SubscriptionRequestModal.svelte";

const user = {
  id: 1,
  firstname: "Max",
  name: "Max Mustermann",
  avatar: undefined,
  is_admin: false,
  onboarding_status: "completed",
  provider: "strava",
} as const;

describe("SubscriptionRequestModal", () => {
  it("re-fetches the requester's subscriptions after sending a request", async () => {
    // POST /api/shop/subscriptions is the send (204); the subsequent
    // GET is the requester's own re-fetch, which is the fix under test.
    const fetchMock = vi.fn((url: string, option?: RequestInit) => {
      if (url.includes("/api/shop/subscriptions")) {
        if (option?.method === "POST") {
          return Promise.resolve(resp(null, 204, true));
        }
        return Promise.resolve(resp([subData({ status: "pending" })]));
      }
      return Promise.resolve(resp(null, 204, true));
    });
    vi.stubGlobal("fetch", fetchMock);
    setUser(user);
    shops.setMap([shopData()]);
    subscriptions.setMap([]);

    requestSubscription(new Shop(shopData()));
    render(SubscriptionRequestModal);

    await fireEvent.click(
      screen.getByRole("button", { name: /send request/i }),
    );

    // The new pending request is in the requester's collection without a
    // page refresh.
    await vi.waitFor(() => {
      expect(
        stateValues(subscriptions).some((s) => s.status === "pending"),
      ).toBe(true);
    });
    expect(
      fetchMock.mock.calls.some(
        ([url, option]) =>
          String(url).includes("/api/shop/subscriptions") &&
          (option as RequestInit | undefined)?.method === "GET",
      ),
    ).toBe(true);
  });
});
