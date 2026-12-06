/* eslint-disable @typescript-eslint/no-explicit-any -- Test fixtures are
 * deliberately loose wire-shape objects feeding the class constructors.
 * `any` keeps the builders flexible without forcing every caller to cast. */
import { render } from "@testing-library/svelte";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { Attachment, attachments } from "../lib/attachment";
import { Part, parts } from "../lib/part";
import { getTypes } from "../lib/types.svelte";
import { stateValues } from "../lib/mapable.svelte";
import { usages } from "../lib/usage";
import { partData, resp, standardUsage } from "../test/helpers";
import Subparts from "./Subparts.svelte";

describe("Subparts", () => {
  beforeEach(async () => {
    // a positioned parent (brake) and the child that hooks it (brake pad)
    const fetchMock = vi.fn((url: string) => {
      if (url.includes("/api/types/part")) {
        return Promise.resolve(
          resp([
            {
              id: 7,
              name: "brake",
              main: 1,
              hooks: [1],
              order: 2,
              group: "Brakes",
              positions: ["front", "rear"],
            },
            {
              id: 6,
              name: "brake pad",
              main: 1,
              hooks: [7],
              order: 4,
              group: "Brakes",
              positions: ["front", "rear"],
            },
            {
              id: 5,
              name: "wheel",
              main: 1,
              hooks: [1],
              order: 3,
              group: "Wheels",
              positions: ["front"],
            },
            {
              id: 3,
              name: "tire",
              main: 1,
              hooks: [5],
              order: 5,
              group: "Tires",
              positions: ["front", "rear"],
            },
          ]),
        );
      }
      if (url.includes("/api/types/activity")) {
        return Promise.resolve(resp([]));
      }
      return Promise.resolve(resp(null));
    });
    vi.stubGlobal("fetch", fetchMock);
    await getTypes();
    parts.setMap([]);
    usages.setMap([]);
    attachments.setMap([]);
  });

  function seed() {
    const brake = new Part(partData({ id: 19, what: 7, name: "Rear Brake A" }));
    const pad = new Part(
      partData({ id: 21, what: 6, name: "Rear Brake Pad A" }),
    );
    parts.setMap([brake, pad]);
    usages.setMap([standardUsage()]);
    return { brake, pad };
  }

  it("shows the subparts of a loose anchor with no row of its own", () => {
    // a spare wheel straight from the shop register: no row at all, the
    // slot flows from the type's first declared slot
    const wheel = new Part(partData({ id: 16, what: 5, name: "Spare Wheel" }));
    const tire = new Part(partData({ id: 17, what: 3, name: "Spare Tire" }));
    parts.setMap([wheel, tire]);
    usages.setMap([standardUsage()]);
    attachments.setMap([
      new Attachment({
        part_id: 17,
        attached: "2023-01-01T00:00:00Z",
        gear: 16,
        position: "front",
        detached: "9100-01-01T00:00:00Z",
        what: 3,
        name: "Spare Tire",
        usage: "u1",
      }),
    ]);
    const attachees = stateValues(attachments).filter(
      (a) => a.gear == wheel.id,
    );
    const { container } = render(Subparts, { part: wheel, attachees });
    expect(container.textContent).toContain("Spare Tire");
  });

  it("shows a detached anchor's subparts in the anchor's last slot", () => {
    const { brake } = seed();
    // the anchor's row: on the bike at the rear slot, detached (loose now)
    attachments.setMap([
      new Attachment({
        part_id: 19,
        attached: "2023-01-01T00:00:00Z",
        gear: 1,
        position: "rear",
        detached: "2026-12-06T00:00:00Z",
        what: 7,
        name: "Rear Brake A",
        usage: "u1",
      }),
      // the pad's row: attached to the loose anchor, at the rear slot
      new Attachment({
        part_id: 21,
        attached: "2026-12-06T00:00:00Z",
        gear: 19,
        position: "rear",
        detached: "9100-01-01T00:00:00Z",
        what: 6,
        name: "Rear Brake Pad A",
        usage: "u1",
      }),
    ]);
    // the rows against the anchor, as the part page derives them
    const attachees = stateValues(attachments).filter(
      (a) => a.gear == brake.id,
    );
    const { container } = render(Subparts, { part: brake, attachees });
    // the slot flows from the anchor: the rear-slot pad renders
    expect(container.textContent).toContain("Rear Brake Pad A");
  });
});
