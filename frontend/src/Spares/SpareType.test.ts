/* eslint-disable @typescript-eslint/no-explicit-any -- Test fixtures are
 * deliberately loose wire-shape objects feeding the class constructors.
 * `any` keeps the builders flexible without forcing every caller to cast. */
import { fireEvent, render } from "@testing-library/svelte";
import { flushSync } from "svelte";
import { beforeEach, describe, expect, it } from "vitest";
import { Part, parts } from "../lib/part";
import { Attachment, attachments } from "../lib/attachment";
import { usages } from "../lib/usage";
import {
  expectFill,
  expectSurface,
  partData,
  standardUsage,
} from "../test/helpers";
import { Type } from "../lib/types.svelte";
import SpareType from "./SpareType.svelte";

describe("SpareType", () => {
  beforeEach(() => {
    parts.setMap([]);
    usages.setMap([]);
    attachments.setMap([]);
  });

  const type = new Type({
    id: 10,
    name: "Wheel",
    main: 1,
    hooks: [1],
    order: 1,
  });

  function seedPart(overrides: Partial<any> = {}) {
    parts.setMap([
      new Part(partData({ vendor: "Rider", model: "700c", ...overrides })),
    ]);
    usages.setMap([standardUsage({ count: 5 })]);
  }

  function renderSpareType() {
    return render(SpareType, {
      type,
      update: () => {},
      attachee: 0,
    });
  }

  it("renders the outer block on the secondary surface and the active part card on the primary surface, with the uniform chip fill", () => {
    seedPart();
    const { container } = renderSpareType();
    expectSurface(container.querySelector(".flex.flex-col"), "secondary");
    // the active part card is a nested block: the contrasting primary surface
    expectSurface(
      container.querySelector("div.flex.flex-col > div.rounded-lg"),
      "primary",
    );
    // the usage chip is the uniform fill, not the card's surface
    expectFill(container.querySelector(".relative.rounded-lg span"));
  });

  it("renders the disposed part card on the darker surface with the emphasized border, reduced opacity, and the uniform chip fill", () => {
    seedPart({ disposed_at: "2025-01-01T00:00:00Z" });
    const { container } = renderSpareType();
    // a disposed part is hidden until show-more is on
    const showMore = container.querySelector("button.rounded-full");
    expect(showMore).toBeTruthy();
    fireEvent.click(showMore!);
    flushSync();
    const partCard = container.querySelector(
      "div.flex.flex-col > div.rounded-lg",
    );
    // the nested spares card is a darker-tone surface on the same-tone
    // container: it composes the darker surface role plus the emphasized
    // border utility; the disposed variant additionally carries reduced
    // opacity
    expect(partCard?.classList.contains("tb-surface-secondary")).toBe(true);
    expect(partCard?.classList.contains("tb-border-emphasized")).toBe(true);
    expect(partCard?.classList.contains("opacity-70")).toBe(true);
    // the chip is the uniform fill regardless of the card's surface color
    expectFill(partCard!.querySelector(".relative.rounded-lg span"));
  });

  it("shows a detached part in the default list: the self-row is not a mount", () => {
    parts.setMap([
      new Part(partData({ id: 1, vendor: "Rider", model: "700c" })),
    ]);
    usages.setMap([standardUsage({ count: 5 })]);
    attachments.setMap([
      new Attachment({
        part_id: 1,
        attached: "2020-01-01T00:00:00Z",
        gear: 9,
        position: "front",
        detached: "2023-01-01T00:00:00Z",
        what: 10,
        name: "Wheel",
        usage: "u1",
      }),
      new Attachment({
        part_id: 1,
        attached: "2023-01-01T00:00:00Z",
        gear: 1,
        position: "front",
        detached: "2999-01-01T00:00:00Z",
        what: 10,
        name: "Wheel",
        usage: "u1",
      }),
    ]);
    const { container } = renderSpareType();
    // the card is visible without show-more (a detached part is not mounted)
    expect(
      container.querySelector("div.flex.flex-col > div.rounded-lg"),
    ).toBeTruthy();
  });
});
