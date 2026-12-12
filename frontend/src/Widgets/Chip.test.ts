import { render, screen } from "@testing-library/svelte";
import { describe, expect, it } from "vitest";
import { Due } from "../lib/serviceplan";
import { expectFill } from "../test/helpers";
import Chip from "./Chip.svelte";

describe("Chip", () => {
  it("renders value and label", () => {
    render(Chip, { label: "Rides", value: "5" });
    expect(screen.getByText("5")).toBeTruthy();
    expect(screen.getByText("Rides")).toBeTruthy();
  });

  it("renders as a plain div without onclick or href", () => {
    render(Chip, { label: "Label", value: "Val" });
    const el = screen.getByText("Val");
    expect(el.closest("a")).toBeNull();
    expect(el.closest("button")).toBeNull();
  });

  it("renders a button when onclick is provided", () => {
    render(Chip, { label: "L", value: "V", onclick: () => {} });
    const btn = screen.getByRole("button");
    expect(btn).toBeTruthy();
  });

  it("renders a link when href is provided", () => {
    render(Chip, { label: "L", value: "V", href: "/part/1" });
    const link = screen.getByRole("link");
    expect(link).toBeTruthy();
    expect((link as HTMLAnchorElement).href).toContain("/part/1");
  });

  it("renders a spinner when disabled and indicator set", () => {
    render(Chip, {
      label: "L",
      value: "V",
      onclick: () => {},
      disabled: true,
      indicator: "syncing",
    });
    const spinner = screen.getByRole("status");
    expect(spinner).toBeTruthy();
    expect(screen.getByText("V")).toBeTruthy();
  });

  it("renders a service badge when the due prop is provided", () => {
    render(Chip, {
      label: "L",
      value: "V",
      due: new Due(50, 100, "ok"),
    });
    const badge = screen.getByText("50%");
    expect(badge).toBeTruthy();
  });

  it("renders the theme's single uniform fill (single tone)", () => {
    render(Chip, { label: "L", value: "V" });
    expectFill(screen.getByText("V"));
  });

  it("renders the changed badge with the old value, aria-labelled", () => {
    render(Chip, { label: "L", value: "V", changed: "old" });
    const badge = screen.getByLabelText("Changed — was old");
    expect(badge.textContent).toBe("old");
  });

  it("trades the uniform fill for the accent tint when changed", () => {
    render(Chip, { label: "L", value: "V", changed: "old" });
    const root = screen.getByText("V").closest(".relative");
    expect(root?.classList.contains("bg-blue-100")).toBe(true);
    expect(root?.classList.contains("tb-fill")).toBe(false);
  });

  it("keeps the uniform fill and renders no badge when unchanged", () => {
    render(Chip, { label: "L", value: "V" });
    expect(screen.queryByLabelText(/^Changed/)).toBeNull();
    expectFill(screen.getByText("V"));
  });

  it("renders the fill role and the focus-ring utility on an interactive chip", () => {
    render(Chip, { label: "L", value: "V", onclick: () => {} });
    const btn = screen.getByRole("button");
    expect(btn.classList.contains("tb-fill")).toBe(true);
    expect(btn.classList.contains("focus:tb-focus-ring")).toBe(true);
  });
});
