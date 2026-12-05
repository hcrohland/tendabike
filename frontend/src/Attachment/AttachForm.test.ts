import { render } from "@testing-library/svelte";
import { describe, expect, it, vi, beforeEach } from "vitest";
import { Part, parts } from "../lib/part";
import { attachments } from "../lib/attachment";
import { getTypes } from "../lib/types.svelte";
import { att, bikeRegistry, partData, resp } from "../test/helpers";
import AttachForm from "./AttachForm.svelte";

// Load the type registry the form reads: the bike (no slot set), the chain
// (single slot) and the light (front/rear slots).
async function loadTypes() {
  const fetchMock = vi.fn();
  fetchMock
    .mockResolvedValueOnce(resp(bikeRegistry()))
    .mockResolvedValueOnce(resp([]));
  vi.stubGlobal("fetch", fetchMock);
  await getTypes();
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
    attachments.setMap([
      att({ part_id: 5, gear: 10, what: 21, position: "front" }),
    ]);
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
