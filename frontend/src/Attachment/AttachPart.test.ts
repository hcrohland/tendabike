/* eslint-disable @typescript-eslint/no-explicit-any -- Test fixtures are
 * deliberately loose wire-shape objects feeding the class constructors. */
import { fireEvent, render, waitFor } from "@testing-library/svelte";
import { describe, expect, it, vi, beforeEach } from "vitest";
import { Part, parts } from "../lib/part";
import { Attachment, attachments } from "../lib/attachment";
import { getTypes } from "../lib/types.svelte";
import { maxDate } from "../lib/utils";
import { partData, resp } from "../test/helpers";
import AttachPart, { attachPart } from "./AttachPart.svelte";

// The type registry: the bike (single slot), the chain (single slot) and
// the light (front/rear slots).
const partTypes = [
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
];

function att(overrides: Partial<any> = {}): Attachment {
  return new Attachment({
    part_id: 7,
    attached: "2023-01-01T00:00:00Z",
    gear: 10,
    position: "rear",
    detached: maxDate.getTime(),
    what: 21,
    name: "part",
    usage: "u1",
    ...overrides,
  });
}

describe("AttachPart", () => {
  let fetchMock: ReturnType<typeof vi.fn>;

  beforeEach(async () => {
    parts.setMap([]);
    attachments.setMap([]);
    fetchMock = vi.fn((url: string) => {
      if (url.includes("/api/types/part")) {
        return Promise.resolve(resp(partTypes));
      }
      if (url.includes("/api/types/activity")) {
        return Promise.resolve(resp([]));
      }
      return Promise.resolve(resp(null));
    });
    vi.stubGlobal("fetch", fetchMock);
    await getTypes();
    // the gear the parts attach to
    parts.setMap([
      new Part(partData({ id: 10, what: 1, name: "My Bike" })),
      new Part(partData({ id: 5, what: 4, name: "Chain" })),
      new Part(partData({ id: 7, what: 21, name: "Light" })),
    ]);
  });

  // choose the gear in the form's gear select (the select without the
  // position name)
  async function chooseGear(container: HTMLElement) {
    const gearSelect = await waitFor(
      () => {
        const el =
          container.querySelector<HTMLSelectElement>("select:not([name])");
        if (!el) throw new Error("no gear select");
        return el;
      },
      { timeout: 2000 },
    );
    fireEvent.change(gearSelect, { target: { value: "10" } });
  }

  function attachBody(): any {
    const call = fetchMock.mock.calls.find((c) =>
      String(c[0]).includes("/api/part/attach"),
    );
    expect(call).toBeTruthy();
    return JSON.parse(call![1].body);
  }

  it("sends the single slot for a single-slot part without a slot selector", async () => {
    const { container } = render(AttachPart);
    attachPart(parts[5]);
    // the form has no position selector: the only select is the gear
    await chooseGear(container);
    expect(container.querySelector('select[name="position"]')).toBeNull();
    fireEvent.click(container.querySelector('button[type="submit"]')!);
    await waitFor(() => expect(attachBody()).toBeTruthy());
    const body = attachBody();
    expect(body.part_id).toBe(5);
    expect(body.all).toBe(true);
    expect(body.gear).toBe(10);
    expect(body.position).toBe("single");
    expect(body.hook).toBeUndefined();
  });

  it("sends the slot prefilled from the gear's live row", async () => {
    attachments.setMap([att()]);
    const { container } = render(AttachPart);
    attachPart(parts[7]);
    await chooseGear(container);
    // the slot select is prefilled from the gear's rear row
    const posSelect = container.querySelector<HTMLSelectElement>(
      'select[name="position"]',
    );
    expect(posSelect).toBeTruthy();
    expect(posSelect!.value).toBe("rear");
    fireEvent.click(container.querySelector('button[type="submit"]')!);
    await waitFor(() => expect(attachBody()).toBeTruthy());
    const body = attachBody();
    expect(body.part_id).toBe(7);
    expect(body.position).toBe("rear");
  });
});
