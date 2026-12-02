import { render } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import { Part, parts } from "../lib/part";
import { getTypes } from "../lib/types.svelte";
import { partData, resp } from "../test/helpers";
import AttachForm from "./AttachForm.svelte";

// Load the type registry the form reads: bike, a non-positioned type
// (chain) and the positioned light type.
async function loadTypes() {
  const fetchMock = vi.fn();
  fetchMock
    .mockResolvedValueOnce(
      resp([
        { id: 1, name: "Bike", main: 1, hooks: [], order: 1, group: null },
        {
          id: 4,
          name: "chain",
          main: 1,
          hooks: [1],
          order: 11,
          group: "Drive train",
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

describe("AttachForm", () => {
  it("offers a position selector with the type's declared positions for a positioned part", async () => {
    await loadTypes();
    parts.setMap([new Part(partData({ id: 5, what: 21 }))]);
    const { container } = render(AttachForm, {
      part: parts[5],
      time: new Date(),
      gear: 1,
      hook: 1,
    });
    const select = container.querySelector('select[name="position"]');
    expect(select).toBeTruthy();
    // the required select leads with its (empty) placeholder option
    const options = [...select!.querySelectorAll("option")].map((o) => o.value);
    expect(options).toEqual(["", "front", "rear"]);
  });

  it("offers no position selector for a non-positioned part", async () => {
    await loadTypes();
    parts.setMap([new Part(partData({ id: 5, what: 4 }))]);
    const { container } = render(AttachForm, {
      part: parts[5],
      time: new Date(),
      gear: 1,
      hook: 1,
    });
    expect(container.querySelector('select[name="position"]')).toBeNull();
  });
});
