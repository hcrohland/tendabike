import { render, screen } from "@testing-library/svelte";
import { beforeEach, describe, expect, it } from "vitest";
import { subscriptions } from "../lib/subscription";
import { Shop, shops, setShop } from "../lib/shop.svelte";
import { setUser } from "../lib/user.svelte";
import { shopData, subData } from "../test/helpers";
import ShopMenu from "./ShopMenu.svelte";

const user = {
  id: 1,
  firstname: "Max",
  name: "Max Mustermann",
  avatar: undefined,
  is_admin: false,
  onboarding_status: "completed",
  provider: "strava",
} as const;

beforeEach(() => {
  setUser(user);
  shops.setMap([]);
  subscriptions.setMap([]);
  setShop(undefined);
});

describe("ShopMenu overview entries", () => {
  it("shows the subscriptions and shops entries with their routes outside the active-shop context", () => {
    render(ShopMenu);
    expect(
      screen.getByRole("link", { name: /find a shop/i }).getAttribute("href"),
    ).toBe("/subscriptions");
    // "Create a shop" reuses the existing create-shop message.
    expect(
      screen.getByRole("link", { name: /create shop/i }).getAttribute("href"),
    ).toBe("/shops");
  });

  it("labels the subscriptions entry My Subscriptions when the user has a subscription", () => {
    subscriptions.setMap([subData()]);
    render(ShopMenu);
    expect(
      screen
        .getByRole("link", { name: /my subscriptions/i })
        .getAttribute("href"),
    ).toBe("/subscriptions");
  });

  it("labels the subscriptions entry Find a shop when the user has no subscription", () => {
    render(ShopMenu);
    expect(
      screen.getByRole("link", { name: /find a shop/i }).getAttribute("href"),
    ).toBe("/subscriptions");
  });

  it("labels the shops entry My Shops when the user owns a shop", () => {
    shops.setMap([shopData()]);
    render(ShopMenu);
    expect(
      screen.getByRole("link", { name: /my shops/i }).getAttribute("href"),
    ).toBe("/shops");
  });

  it("labels the shops entry Create a shop when the user owns no shop", () => {
    render(ShopMenu);
    expect(
      screen.getByRole("link", { name: /create shop/i }).getAttribute("href"),
    ).toBe("/shops");
  });

  it("does not show the old Manage entry", () => {
    render(ShopMenu);
    expect(screen.queryByRole("link", { name: /manage/i })).toBeNull();
  });

  it("hides the overview entries in the active-shop context", () => {
    shops.setMap([shopData()]);
    subscriptions.setMap([subData()]);
    setShop(new Shop(shopData()));
    render(ShopMenu);
    expect(screen.queryByRole("link", { name: /subscriptions/i })).toBeNull();
    expect(screen.queryByRole("link", { name: /find a shop/i })).toBeNull();
    expect(screen.queryByRole("link", { name: /my shops/i })).toBeNull();
    expect(screen.queryByRole("link", { name: /create shop/i })).toBeNull();
  });
});

describe("ShopMenu enter-shop actions", () => {
  it("keeps the single Enter {shop} action for one shop", () => {
    shops.setMap([shopData()]);
    render(ShopMenu);
    expect(screen.getByText("Enter Velo Shop")).toBeTruthy();
  });

  it("keeps the Enter shop list trigger for several shops", () => {
    shops.setMap([shopData(), shopData({ id: 11, name: "Second Shop" })]);
    render(ShopMenu);
    expect(screen.getByText("Enter shop")).toBeTruthy();
    // The single-shop label is not the multi-shop form.
    expect(screen.queryByText("Enter Velo Shop")).toBeNull();
  });
});
