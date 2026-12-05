/* eslint-disable @typescript-eslint/no-explicit-any -- Test fixtures are
 * deliberately loose wire-shape objects feeding the class constructors.
 * `any` keeps the builders flexible without forcing every caller to cast. */
import { describe, expect, it, vi, beforeEach } from "vitest";
import { buildAssemblyTree, type TreeNode } from "./assembly";
import { Attachment } from "./attachment";
import { getTypes, types, type Type } from "./types.svelte";
import { maxDate } from "./utils";
import { resp } from "../test/helpers";

// The canonical bike registry the tree derives from: the bike (single),
// the two wheel types (one slot each) and the tire (both slots, hooking
// both wheels).
function partTypes(): any[] {
  return [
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
      id: 2,
      name: "front wheel",
      main: 1,
      hooks: [1],
      order: 5,
      group: "Wheels",
      positions: ["front"],
    },
    {
      id: 3,
      name: "tire",
      main: 1,
      hooks: [2, 5],
      order: 7,
      group: "Tires",
      positions: ["front", "rear"],
    },
    {
      id: 5,
      name: "rear wheel",
      main: 1,
      hooks: [1],
      order: 6,
      group: "Wheels",
      positions: ["rear"],
    },
  ];
}

async function loadTypes() {
  const fetchMock = vi.fn();
  fetchMock
    .mockResolvedValueOnce(resp(partTypes()))
    .mockResolvedValueOnce(resp([]));
  vi.stubGlobal("fetch", fetchMock);
  await getTypes();
}

function att(overrides: Partial<any> = {}): Attachment {
  return new Attachment({
    part_id: 1,
    attached: "2023-01-01T00:00:00Z",
    gear: 100,
    position: "single",
    detached: maxDate.getTime(),
    what: 10,
    name: "part",
    usage: "u1",
    ...overrides,
  });
}

describe("buildAssemblyTree", () => {
  beforeEach(async () => {
    await loadTypes();
  });

  it("pairs each front-slot row with the front-slot parent row", () => {
    const tree = buildAssemblyTree(types[1] as Type, "single", [
      att({ part_id: 2, what: 2, position: "front" }), // front wheel
      att({ part_id: 3, what: 5, position: "rear" }), // rear wheel
      att({ part_id: 7, what: 3, position: "front" }), // front tire
      att({ part_id: 8, what: 3, position: "rear" }), // rear tire
    ]);
    // two wheel nodes, in the type's listed order
    expect(tree).toHaveLength(2);
    const [frontWheel, rearWheel] = tree;
    expect(frontWheel.type.id).toBe(2);
    expect(frontWheel.position).toBe("front");
    expect(frontWheel.attachments.map((a) => a.part_id)).toEqual([2]);
    expect(rearWheel.type.id).toBe(5);
    expect(rearWheel.position).toBe("rear");
    expect(rearWheel.attachments.map((a) => a.part_id)).toEqual([3]);
    // the front tire nests under the front wheel, the rear under the rear
    expect(frontWheel.children).toHaveLength(1);
    expect(frontWheel.children[0].type.id).toBe(3);
    expect(frontWheel.children[0].position).toBe("front");
    expect(frontWheel.children[0].attachments.map((a) => a.part_id)).toEqual([
      7,
    ]);
    expect(rearWheel.children).toHaveLength(1);
    expect(rearWheel.children[0].type.id).toBe(3);
    expect(rearWheel.children[0].position).toBe("rear");
    expect(rearWheel.children[0].attachments.map((a) => a.part_id)).toEqual([
      8,
    ]);
  });

  it("does not nest a child under a parent at a conflicting slot", () => {
    // a rear tire with no rear wheel: the front wheel cannot adopt it
    const tree = buildAssemblyTree(types[1] as Type, "single", [
      att({ part_id: 2, what: 2, position: "front" }),
      att({ part_id: 8, what: 3, position: "rear" }),
    ]);
    expect(tree).toHaveLength(1);
    expect(tree[0].type.id).toBe(2);
    expect(tree[0].children).toEqual([]);
  });

  it("lets a single-slot parent adopt children at any of their slots", async () => {
    // a positioned child type hooking the single-slot bike directly
    const fetchMock = vi.fn();
    fetchMock
      .mockResolvedValueOnce(
        resp([
          ...partTypes(),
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
    const tree = buildAssemblyTree(types[1] as Type, "single", [
      att({ part_id: 40, what: 21, position: "front" }),
      att({ part_id: 41, what: 21, position: "rear" }),
    ]);
    expect(tree.map((n) => n.position)).toEqual(["front", "rear"]);
    expect(tree[0].attachments.map((a) => a.part_id)).toEqual([40]);
    expect(tree[1].attachments.map((a) => a.part_id)).toEqual([41]);
  });

  it("derives a sub-assembly from the anchor's own slot", () => {
    // a loose spare wheel carrying a tire: the anchor's slot (front) locks
    // the children
    const tree = buildAssemblyTree(types[2] as Type, "front", [
      att({ part_id: 7, what: 3, position: "front" }),
      att({ part_id: 8, what: 3, position: "rear" }),
    ]);
    expect(tree).toHaveLength(1);
    expect(tree[0].type.id).toBe(3);
    expect(tree[0].position).toBe("front");
    expect(tree[0].attachments.map((a) => a.part_id)).toEqual([7]);
  });

  it("omits slots without rows", () => {
    const tree = buildAssemblyTree(types[1] as Type, "single", [
      att({ part_id: 2, what: 2, position: "front" }),
    ]);
    expect(tree).toHaveLength(1);
    expect(tree[0].type.id).toBe(2);
  });

  it("keeps the slot's history rows, newest first", () => {
    const tree = buildAssemblyTree(types[1] as Type, "single", [
      att({ part_id: 2, what: 2, position: "front" }), // front wheel
      att({
        part_id: 7,
        what: 3,
        position: "front",
        attached: "2020-01-01T00:00:00Z",
        detached: "2022-01-01T00:00:00Z",
      }),
      att({ part_id: 8, what: 3, position: "front" }),
    ]);
    expect(tree).toHaveLength(1);
    const tireNode = tree[0].children[0];
    expect(tireNode.attachments.map((a) => a.part_id)).toEqual([8, 7]);
  });

  it("returns no nodes for an empty assembly", () => {
    const tree = buildAssemblyTree(types[1] as Type, "single", []);
    expect(tree).toEqual([]);
  });

  it("orders the nodes by the type's order", async () => {
    const fetchMock = vi.fn();
    fetchMock
      .mockResolvedValueOnce(
        resp([
          ...partTypes(),
          {
            id: 4,
            name: "chain",
            main: 1,
            hooks: [1],
            order: 2,
            group: "Drive train",
            positions: ["single"],
          },
        ]),
      )
      .mockResolvedValueOnce(resp([]));
    vi.stubGlobal("fetch", fetchMock);
    await getTypes();
    const tree = buildAssemblyTree(types[1] as Type, "single", [
      att({ part_id: 2, what: 2, position: "front" }),
      att({ part_id: 9, what: 4, position: "single" }),
    ]);
    expect(tree.map((n: TreeNode) => n.type.id)).toEqual([4, 2]);
  });
});
