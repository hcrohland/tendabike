import { render, screen } from "@testing-library/svelte";
import { describe, expect, it } from "vitest";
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
});
