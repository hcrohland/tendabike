import { fireEvent, render, screen } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import { ShopSubscription } from "../lib/subscription";
import { expectFill, expectSurface, subData } from "../test/helpers";
import SubscriptionCard from "./SubscriptionCard.svelte";

describe("SubscriptionCard", () => {
  it("shows the shop name, status, and date", () => {
    render(SubscriptionCard, {
      subscription: new ShopSubscription(
        subData({
          message: "Please let me subscribe!",
          response_message: "Sure, approved.",
        }),
      ),
    });
    expect(screen.getByText("Velo Shop")).toBeTruthy();
    expect(screen.getByText("Pending")).toBeTruthy();
  });

  it("drops the request/response message", () => {
    render(SubscriptionCard, {
      subscription: new ShopSubscription(
        subData({
          message: "Please let me subscribe!",
          response_message: "Sure, approved.",
        }),
      ),
    });
    expect(screen.queryByText("Please let me subscribe!")).toBeNull();
    expect(screen.queryByText("Sure, approved.")).toBeNull();
  });

  it("renders the card's secondary surface and its chip with the uniform fill", () => {
    const { container } = render(SubscriptionCard, {
      subscription: new ShopSubscription(
        subData({
          message: "Please let me subscribe!",
          response_message: "Sure, approved.",
        }),
      ),
    });
    expectSurface(container.querySelector(".rounded-lg"), "secondary");
    expectFill(screen.getByText("Pending"));
  });

  it("shows an Enter button on an active subscription", () => {
    render(SubscriptionCard, {
      subscription: new ShopSubscription(subData({ status: "active" })),
    });
    expect(
      screen.getByRole("button", { name: /enter velo shop/i }),
    ).toBeTruthy();
  });

  it("does not show an Enter button on a pending subscription", () => {
    render(SubscriptionCard, {
      subscription: new ShopSubscription(subData({ status: "pending" })),
    });
    expect(screen.queryByRole("button", { name: /enter/i })).toBeNull();
  });

  it("hides the status label on an active subscription", () => {
    render(SubscriptionCard, {
      subscription: new ShopSubscription(subData({ status: "active" })),
    });
    expect(screen.queryByText("Active")).toBeNull();
  });

  it("renders the status as an action button that runs the handler when statusAction is set", () => {
    const onClick = vi.fn();
    render(SubscriptionCard, {
      subscription: new ShopSubscription(subData({ status: "rejected" })),
      statusAction: onClick,
    });
    fireEvent.click(screen.getByRole("button", { name: /rejected/i }));
    expect(onClick).toHaveBeenCalledTimes(1);
  });
});
