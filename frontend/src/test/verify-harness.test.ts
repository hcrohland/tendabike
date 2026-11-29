import { render, screen } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import Example from "../../verify/Example.svelte";

// Smoke test for the component-verification harness (frontend/verify/).
// Mounts the harness example in jsdom and checks the surface/fill role
// classes and the modifier utilities, so a broken import, $app/* stub, or
// entry is caught here when the stack moves. It is not a rendering check: the
// theme is verified in a real browser per docs/component-verify.md.
describe("verify harness", () => {
  it("mounts the harness example with its surface/fill role classes", async () => {
    render(Example);

    // A card renders its color's surface; its chip is the single uniform fill.
    const card = screen.getByTestId("scenario-card");
    expect(card.querySelector(".tb-surface-secondary")).toBeTruthy();
    expect(card.querySelector(".tb-fill")).toBeTruthy();

    // A nested card flips: the outer is the secondary surface, the inner the
    // primary surface.
    const nested = screen.getByTestId("scenario-nested");
    expect(nested.querySelector(".tb-surface-secondary")).toBeTruthy();
    expect(nested.querySelector(".tb-surface-primary")).toBeTruthy();

    // The fill buttons render.
    expect(screen.getByTestId("fill-primary")).toBeTruthy();
    expect(screen.getByTestId("fill-secondary")).toBeTruthy();

    // The plan block renders its secondary card with the nested
    // primary row inside.
    const planblock = screen.getByTestId("scenario-planblock");
    expect(planblock.querySelector(".tb-surface-secondary")).toBeTruthy();
    expect(planblock.querySelector(".tb-surface-primary")).toBeTruthy();

    // The service history card renders its secondary surface.
    const servicehist = screen.getByTestId("scenario-servicehist");
    expect(servicehist.querySelector(".tb-surface-secondary")).toBeTruthy();

    // The shop card renders its secondary surface with the uniform
    // chip fill.
    const shopcard = screen.getByTestId("scenario-shopcard");
    expect(shopcard.querySelector(".tb-surface-secondary")).toBeTruthy();
    expect(shopcard.querySelector(".tb-fill")).toBeTruthy();

    // The spare-type selector renders its secondary outer surface
    // with the active part card on the contrasting primary surface and the
    // uniform chip fill.
    const sparetype = screen.getByTestId("scenario-sparetype");
    expect(sparetype.querySelector(".tb-surface-secondary")).toBeTruthy();
    expect(sparetype.querySelector(".tb-surface-primary")).toBeTruthy();
    expect(sparetype.querySelector(".tb-fill")).toBeTruthy();

    // The admin card renders its secondary surface with the
    // uniform chip fill.
    const admincard = screen.getByTestId("scenario-admincard");
    expect(admincard.querySelector(".tb-surface-secondary")).toBeTruthy();
    expect(admincard.querySelector(".tb-fill")).toBeTruthy();

    // The offline banner renders its secondary surface once the (stubbed)
    // providers fetch settles with an empty enabled set.
    await vi.waitFor(() => {
      expect(
        screen
          .getByTestId("scenario-offline")
          .querySelector(".tb-surface-secondary"),
      ).toBeTruthy();
    });

    // The modifier utilities render: a standard border, an emphasized
    // border, and a focus ring. (Their computed colors are asserted in a real
    // browser per docs/component-verify.md.)
    expect(
      screen.getByTestId("mod-border").classList.contains("tb-border"),
    ).toBe(true);
    expect(
      screen
        .getByTestId("mod-border-emphasized")
        .classList.contains("tb-border-emphasized"),
    ).toBe(true);
    expect(
      screen.getByTestId("mod-focus-ring").classList.contains("tb-focus-ring"),
    ).toBe(true);

    // The new roles render: a faint-text role, a heading-text role, and a
    // faint border utility. (Their computed colors are asserted in a real
    // browser per docs/component-verify.md.)
    expect(
      screen.getByTestId("text-faint").classList.contains("tb-text-faint"),
    ).toBe(true);
    expect(
      screen.getByTestId("text-heading").classList.contains("tb-text-heading"),
    ).toBe(true);
    expect(
      screen.getByTestId("border-faint").classList.contains("tb-border-faint"),
    ).toBe(true);

    // The active nav link renders (the tb-text-active! role class is present
    // on the active anchor in the NavUl).
    expect(screen.getByTestId("nav-active-link")).toBeTruthy();
  });
});
