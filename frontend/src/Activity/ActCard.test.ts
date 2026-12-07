import { render, screen } from "@testing-library/svelte";
import { describe, expect, it } from "vitest";
import { Activity } from "../lib/activity";
import { activity, expectFill } from "../test/helpers";
import ActCard from "./ActCard.svelte";

describe("ActCard", () => {
  it("renders the card's primary surface", () => {
    render(ActCard, { activity: activity() });
    const card = screen.getByText("Ride").closest(".tb-surface-primary");
    expect(card).toBeTruthy();
    // the card is the light surface, not the darker one
    expect(card?.classList.contains("tb-surface-secondary")).toBe(false);
  });

  it("renders its metric chips with the single uniform fill", () => {
    render(ActCard, { activity: activity() });
    expectFill(screen.getByText("1:00"));
  });

  it("shows the climb value as descend for a descend-less activity", () => {
    render(ActCard, {
      activity: new Activity({
        id: "strava:2",
        user_id: 1,
        what: 301,
        name: "Partial Ride",
        start: "2024-05-01T08:00:00Z",
        climb: 150,
        distance: 12345,
        time: 3600,
        duration: 3600,
        energy: 0,
      }),
    });
    // the chip the ↓m label sits on reads the climb value — the same rule
    // the usage totals apply through add()
    const value = screen.getByText("↓m").previousElementSibling;
    expect(value?.textContent?.trim()).toBe("150");
  });
});
