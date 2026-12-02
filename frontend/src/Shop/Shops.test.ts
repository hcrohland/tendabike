import { render, screen } from "@testing-library/svelte";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { shops } from "../lib/shop.svelte";
import { setUser } from "../lib/user.svelte";
import { resp, shopData } from "../test/helpers";
import Shops from "./Shops.svelte";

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
  vi.stubGlobal(
    "fetch",
    vi.fn().mockImplementation(() => Promise.resolve(resp([], 200, true))),
  );
  setUser(user);
  shops.setMap([]);
});

/// Seed a shop owned by the current user so the owner list renders.
function seedOwnedShop(id: number) {
  shops.setMap([shopData({ id })]);
}

describe("Shops page", () => {
  it("keeps the stable My Shops heading", () => {
    render(Shops);
    expect(screen.getByText("My Shops")).toBeTruthy();
  });

  it("shows the create-first empty state when the user owns no shop", () => {
    render(Shops);
    expect(screen.getByText("You don't have any shops yet.")).toBeTruthy();
    expect(screen.getByText("Create Your First Shop")).toBeTruthy();
  });

  it("lists the owned shops with the create-shop action when the user owns shops", () => {
    seedOwnedShop(10);
    render(Shops);
    expect(screen.getByText("Velo Shop")).toBeTruthy();
    expect(screen.getByText("Create Shop")).toBeTruthy();
    expect(screen.queryByText("You don't have any shops yet.")).toBeNull();
  });
});
