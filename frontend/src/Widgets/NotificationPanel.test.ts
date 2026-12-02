import { fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { goto } from "$app/navigation";
import { notifications } from "../lib/notification.svelte";
import type {
  Notification,
  NotificationKindData,
  NotificationKindName,
} from "../lib/notification.svelte";
import { Part, parts } from "../lib/part";
import { shops, setShop } from "../lib/shop.svelte";
import { setUser } from "../lib/user.svelte";
import { resp } from "../test/helpers";
import NotificationPanel from "./NotificationPanel.svelte";

vi.mock("$app/navigation", () => ({
  goto: vi.fn(),
}));

let fetchMock: ReturnType<typeof vi.fn>;

beforeEach(() => {
  fetchMock = vi
    .fn()
    .mockImplementation(() => Promise.resolve(resp(null, 204, true)));
  vi.stubGlobal("fetch", fetchMock);
  vi.mocked(goto).mockClear();
  setUser(user);
  notifications.setMap([]);
  parts.setMap([]);
  shops.setMap([]);
  setShop(undefined);
});

const user = {
  id: 1,
  firstname: "Max",
  name: "Max Mustermann",
  avatar: undefined,
  is_admin: false,
  onboarding_status: "completed",
  provider: "strava",
} as const;

function seedNotification(
  overrides: {
    kind?: NotificationKindName;
    data?: NotificationKindData;
  } & Partial<Omit<Notification, "kind" | "data">> = {},
) {
  const { kind = "sub_request", data, ...rest } = overrides;
  notifications.setMap([
    {
      id: "n1",
      recipient: 1,
      lifecycle: "persistent",
      kind,
      data,
      state: "new",
      created_at: "2026-01-01T00:00:00Z",
      ...rest,
    },
  ]);
}

function seedPart(id: number, name: string, shop: number | null = null) {
  parts.setMap([
    new Part({
      id,
      owner: 1,
      what: 10,
      name,
      vendor: "",
      model: "",
      purchase: "2023-01-01T00:00:00Z",
      last_used: "2024-01-01T00:00:00Z",
      disposed_at: null,
      usage: "u1",
      shop,
    }),
  ]);
}

describe("NotificationPanel body precedence", () => {
  it("shows the notification's message in the body when one is present", () => {
    seedNotification({ message: "Please let me subscribe to your shop!" });
    render(NotificationPanel, { close: () => {} });
    expect(
      screen.getByText("Please let me subscribe to your shop!"),
    ).toBeTruthy();
  });

  it("shows the part name and shop name in a part notification's body", () => {
    seedNotification({
      kind: "part_registered",
      data: { part_id: 5, shop_name: "Velo Shop", part_name: "Front Tire" },
    });
    render(NotificationPanel, { close: () => {} });
    expect(
      screen.getByText("Front Tire registered into Velo Shop."),
    ).toBeTruthy();
  });

  it("shows the part name and shop name even when the part is absent from client state", () => {
    // No part seeded in client state — the names come from the notification.
    seedNotification({
      kind: "part_registered",
      data: { part_id: 999, shop_name: "Velo Shop", part_name: "Front Tire" },
    });
    render(NotificationPanel, { close: () => {} });
    expect(
      screen.getByText("Front Tire registered into Velo Shop."),
    ).toBeTruthy();
  });

  it("shows the shop name in a subscription-request body", () => {
    seedNotification({
      kind: "sub_request",
      data: { shop_name: "Velo Shop" },
    });
    render(NotificationPanel, { close: () => {} });
    expect(
      screen.getByText(
        "A user requested to subscribe to Velo Shop. Review their request and respond.",
      ),
    ).toBeTruthy();
  });

  it("shows the shop name in a subscription-cancelled body", () => {
    seedNotification({
      kind: "sub_cancelled",
      data: { shop_name: "Velo Shop" },
    });
    render(NotificationPanel, { close: () => {} });
    expect(
      screen.getByText("A subscription for Velo Shop was cancelled."),
    ).toBeTruthy();
  });

  it("falls back to the kind-based body when no message is present", () => {
    seedNotification({
      kind: "sub_response",
      data: { subscription_id: 1, shop_id: 1, shop_name: "Velo Shop" },
    });
    render(NotificationPanel, { close: () => {} });
    expect(
      screen.getByText("Velo Shop responded to your subscription request."),
    ).toBeTruthy();
  });

  it("prefers the message over the kind-based body when both are present", () => {
    seedNotification({
      kind: "part_registered",
      data: { part_id: 5, shop_name: "Velo Shop", part_name: "Front Tire" },
      message: "Your wheel was registered to a shop",
    });
    render(NotificationPanel, { close: () => {} });
    expect(
      screen.getByText("Your wheel was registered to a shop"),
    ).toBeTruthy();
    expect(
      screen.queryByText("Front Tire registered into Velo Shop."),
    ).toBeNull();
  });
});

describe("NotificationPanel navigation", () => {
  it("a subscription request navigates to the shops page on the shop-owner tab and marks it read", async () => {
    seedNotification({ kind: "sub_request" });
    render(NotificationPanel, { close: () => {} });
    fireEvent.click(screen.getByText("Shop subscription request"));
    expect(goto).toHaveBeenCalledWith("/shops?tab=my-shops");
    await waitFor(() => {
      expect(fetchMock).toHaveBeenCalledWith(
        "/api/notification/n1/read",
        expect.anything(),
      );
    });
  });

  it("a subscription response navigates to the shops page on the my-subscriptions tab", () => {
    seedNotification({ kind: "sub_response" });
    render(NotificationPanel, { close: () => {} });
    fireEvent.click(screen.getByText("Shop subscription response"));
    expect(goto).toHaveBeenCalledWith("/shops?tab=my-subscriptions");
  });

  it("a subscription cancelled entry navigates to the shops page on the shop-owner tab", () => {
    seedNotification({ kind: "sub_cancelled" });
    render(NotificationPanel, { close: () => {} });
    fireEvent.click(screen.getByText("Subscription cancelled"));
    expect(goto).toHaveBeenCalledWith("/shops?tab=my-shops");
  });

  it("a part registered entry does not navigate (informational)", () => {
    seedPart(5, "Wheel", 10);
    seedNotification({
      kind: "part_registered",
      data: { part_id: 5 },
    });
    render(NotificationPanel, { close: () => {} });
    fireEvent.click(screen.getByText("Part registered"));
    expect(goto).not.toHaveBeenCalled();
  });

  it("a part unregistered entry does not navigate (informational)", () => {
    seedPart(5, "Wheel", null);
    seedNotification({
      kind: "part_unregistered",
      data: { part_id: 5 },
    });
    render(NotificationPanel, { close: () => {} });
    fireEvent.click(screen.getByText("Part unregistered"));
    expect(goto).not.toHaveBeenCalled();
  });

  it("the dismiss control dismisses without triggering navigation", async () => {
    seedNotification({ kind: "sub_request" });
    render(NotificationPanel, { close: () => {} });
    fireEvent.click(screen.getByRole("button", { name: "Dismiss" }));
    expect(goto).not.toHaveBeenCalled();
    await waitFor(() => {
      expect(fetchMock).toHaveBeenCalledWith(
        "/api/notification/n1/read",
        expect.anything(),
      );
    });
  });
});

describe("NotificationPanel delete", () => {
  it("a persistent notification shows a delete button that fires the delete API without navigating", async () => {
    seedNotification({ kind: "sub_request", lifecycle: "persistent" });
    render(NotificationPanel, { close: () => {} });
    fireEvent.click(screen.getByRole("button", { name: "Delete" }));
    expect(goto).not.toHaveBeenCalled();
    await waitFor(() => {
      expect(fetchMock).toHaveBeenCalledWith(
        "/api/notification/n1",
        expect.anything(),
      );
    });
  });

  it("a seen persistent notification still shows a delete button", () => {
    seedNotification({
      kind: "sub_request",
      lifecycle: "persistent",
      state: "seen",
    });
    render(NotificationPanel, { close: () => {} });
    expect(screen.getByRole("button", { name: "Delete" })).toBeTruthy();
  });

  it("a transient notification has no delete button", () => {
    seedNotification({
      kind: "part_registered",
      lifecycle: "transient",
      data: { part_id: 5 },
    });
    render(NotificationPanel, { close: () => {} });
    expect(screen.queryByRole("button", { name: "Delete" })).toBeNull();
  });
});
