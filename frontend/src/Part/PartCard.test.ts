import { fireEvent, render } from "@testing-library/svelte";
import { flushSync } from "svelte";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { Attachment } from "../lib/attachment";
import { Part, parts } from "../lib/part";
import { getTypes, types, type Position } from "../lib/types.svelte";
import { usages } from "../lib/usage";
import {
  expectSurface,
  partData,
  resp,
  standardUsage,
  typesFetch,
} from "../test/helpers";
import PartCard from "./PartCard.svelte";

describe("PartCard", () => {
  let fetchMock: ReturnType<typeof typesFetch>;

  beforeEach(async () => {
    fetchMock = typesFetch();
    vi.stubGlobal("fetch", fetchMock);
    await getTypes();
    parts.setMap([]);
    usages.setMap([]);
  });

  function att(
    partId: number,
    gear: number,
    name: string,
    attached = "2024-01-01T00:00:00Z",
    detached = "2999-01-01T00:00:00Z",
    position: Position = "front",
  ) {
    return new Attachment({
      part_id: partId,
      attached,
      gear,
      position,
      detached,
      what: 10,
      name,
      usage: "u1",
    });
  }

  function seed() {
    const part = new Part(partData());
    const child = new Part(partData({ id: 8, name: "Inner Wheel" }));
    parts.setMap([part, child]);
    usages.setMap([standardUsage()]);
    return { part, child };
  }

  it("renders the card's secondary surface by default", () => {
    seed();
    const { container } = render(PartCard, {
      attachments: [att(7, 9, "Wheel")],
      type: types[10],
      children: [],
    });
    expectSurface(container.querySelector(".rounded-lg"), "secondary");
  });

  it("renders a nested child card on the contrasting (primary) surface", () => {
    seed();
    const { container } = render(PartCard, {
      attachments: [att(7, 9, "Wheel")],
      type: types[10],
      children: [
        {
          attachments: [att(8, 7, "Inner Wheel")],
          type: types[10],
          children: [],
        },
      ],
    });
    expectSurface(container.querySelector(".mt-3 .rounded-lg"), "primary");
  });

  it("renders the primary surface with a secondary child when given color=primary", () => {
    seed();
    const { container } = render(PartCard, {
      attachments: [att(7, 9, "Wheel")],
      type: types[10],
      children: [
        {
          attachments: [att(8, 7, "Inner Wheel")],
          type: types[10],
          children: [],
        },
      ],
      color: "primary",
    });
    expectSurface(container.querySelector(".rounded-lg"), "primary");
    expectSurface(container.querySelector(".mt-3 .rounded-lg"), "secondary");
  });

  it("renders the part history block on the contrasting (primary) surface", () => {
    seed();
    const { container } = render(PartCard, {
      attachments: [
        att(7, 9, "Wheel"),
        att(7, 9, "Wheel", "2020-01-01T00:00:00Z", "2023-01-01T00:00:00Z"),
      ],
      type: types[10],
      children: [],
    });
    const showMore = container.querySelector("button.rounded-full");
    expect(showMore).toBeTruthy();
    fireEvent.click(showMore!);
    flushSync();
    expectSurface(container.querySelector(".opacity-70"), "primary");
  });

  it("shows the free-slot state for a detached latest row (no occupant name in the header)", () => {
    const part = new Part(partData({ id: 7, name: "Wheel" }));
    parts.setMap([part]);
    usages.setMap([standardUsage()]);
    const { container } = render(PartCard, {
      attachments: [
        att(7, 9, "Wheel", "2020-01-01T00:00:00Z", "2023-01-01T00:00:00Z"),
      ],
      type: types[10],
      children: [],
    });
    // the header names no occupant: the free slot shows the history toggle
    const name = container.querySelector("span.font-medium");
    expect(name).toBeNull();
    const showMore = container.querySelector("button.rounded-full");
    expect(showMore).toBeTruthy();
  });

  it("lists the detached occupant in the free slot's history with period and usage", () => {
    const part = new Part(partData({ id: 7, name: "Wheel" }));
    parts.setMap([part]);
    usages.setMap([standardUsage()]);
    const { container } = render(PartCard, {
      attachments: [
        att(7, 9, "Wheel", "2020-01-01T00:00:00Z", "2023-01-01T00:00:00Z"),
      ],
      type: types[10],
      children: [],
    });
    const showMore = container.querySelector("button.rounded-full");
    expect(showMore).toBeTruthy();
    fireEvent.click(showMore!);
    flushSync();
    const card = container.querySelector(".opacity-70");
    expect(card).toBeTruthy();
    const text = card!.textContent ?? "";
    // the past occupant, with the period it sat on the gear
    expect(text).toContain("Wheel");
    expect(text).toContain("2020");
    expect(text).toContain("2023");
    // and its usage metrics (the standard usage's hour and energy chips)
    expect(text).toContain("1:00");
    expect(text).toContain("100");
  });

  it("renders the position in the type label for a positioned attachment", async () => {
    // Load the positioned light type on top of the base fixture
    const lightFetch = vi.fn();
    lightFetch
      .mockResolvedValueOnce(
        resp([
          { id: 10, name: "Wheel", main: 1, hooks: [1], order: 1 },
          {
            id: 21,
            name: "light",
            main: 1,
            hooks: [1],
            order: 21,
            group: "Light",
            positions: ["front", "rear"],
          },
        ]),
      )
      .mockResolvedValueOnce(resp([]));
    vi.stubGlobal("fetch", lightFetch);
    await getTypes();

    parts.setMap([new Part(partData({ id: 7, what: 21 }))]);
    usages.setMap([standardUsage()]);
    const { container } = render(PartCard, {
      attachments: [
        att(
          7,
          9,
          "Light",
          "2024-01-01T00:00:00Z",
          "2999-01-01T00:00:00Z",
          "front",
        ),
      ],
      type: types[21],
      children: [],
    });
    // the header's type label composes position + name: "front light"
    const label = container.querySelector("span.text-xs.uppercase");
    expect(label?.textContent).toBe("front light");
  });
});
