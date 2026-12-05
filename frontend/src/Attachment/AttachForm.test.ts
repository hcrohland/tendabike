/* eslint-disable @typescript-eslint/no-explicit-any -- Test fixtures are
 * deliberately loose wire-shape objects feeding the class constructors. */
import { render } from "@testing-library/svelte";
import { describe, expect, it, vi, beforeEach } from "vitest";
import { Part, parts } from "../lib/part";
import { Attachment, attachments } from "../lib/attachment";
import { getTypes } from "../lib/types.svelte";
import { maxDate } from "../lib/utils";
import { partData, resp } from "../test/helpers";
import AttachForm from "./AttachForm.svelte";

// Load the type registry the form reads: the bike (single slot), the chain
// (single slot) and the light (front/rear slots).
async function loadTypes() {
  const fetchMock = vi.fn();
  fetchMock
    .mockResolvedValueOnce(
      resp([
        {
          id: 1,
          name: "Bike",
          main: 1,
          hooks: [],
          order: 1,
          group: null,
          positions: ["single"],
        },
        {
          id: 4,
          name: "chain",
          main: 1,
          hooks: [1],
          order: 11,
          group: "Drive train",
          positions: ["single"],
        },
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
  vi.stubGlobal("fetch", fetchMock);
  await getTypes();
}

function att(overrides: Partial<any> = {}): Attachment {
  return new Attachment({
    part_id: 5,
    attached: "2023-01-01T00:00:00Z",
    gear: 10,
    position: "front",
    detached: maxDate.getTime(),
    what: 21,
    name: "part",
    usage: "u1",
    ...overrides,
  });
}

function reset() {
  parts.setMap([]);
  attachments.setMap([]);
}

describe("AttachForm", () => {
  beforeEach(reset);

  it("offers a slot selector with the type's declared slots for a multi-slot part", async () => {
    await loadTypes();
    parts.setMap([new Part(partData({ id: 5, what: 21 }))]);
    const { container } = render(AttachForm, {
      part: parts[5],
      time: new Date(),
      gear: 1,
    });
    const select = container.querySelector('select[name="position"]');
    expect(select).toBeTruthy();
    // the required select leads with its (empty) placeholder option
    const options = [...select!.querySelectorAll("option")].map((o) => o.value);
    expect(options).toEqual(["", "front", "rear"]);
  });

  it("offers no slot selector for a single-slot part", async () => {
    await loadTypes();
    parts.setMap([new Part(partData({ id: 5, what: 4 }))]);
    const { container } = render(AttachForm, {
      part: parts[5],
      time: new Date(),
      gear: 1,
    });
    expect(container.querySelector('select[name="position"]')).toBeNull();
  });

  it("prefills the slot from the gear's live row", async () => {
    await loadTypes();
    parts.setMap([new Part(partData({ id: 5, what: 21 }))]);
    attachments.setMap([att({ gear: 10 })]);
    const { container } = render(AttachForm, {
      part: parts[5],
      time: new Date(),
      gear: 10,
    });
    const select = container.querySelector<HTMLSelectElement>(
      'select[name="position"]',
    );
    expect(select?.value).toBe("front");
  });
});
