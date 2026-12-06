/* eslint-disable @typescript-eslint/no-explicit-any -- Test fixtures are
 * deliberately loose wire-shape objects feeding the class constructors.
 * `any` keeps the builders flexible without forcing every caller to cast. */
import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  getTypes,
  types,
  Type,
  getCategory,
  localizePosition,
} from "./types.svelte";
import { Activity, activities } from "./activity";
import { Part, parts } from "./part";
import type { Map } from "./mapable.svelte";
import { resp } from "../test/helpers";

function partTypes(): any[] {
  return [
    {
      id: 1,
      name: "Bike",
      main: 1,
      hooks: [1, 2],
      order: 1,
      group: "gear",
      positions: [],
    },
    {
      id: 50,
      name: "Wheel front",
      main: 1,
      hooks: [],
      order: 2,
      group: "wheels",
      positions: ["front"],
    },
    {
      id: 51,
      name: "Wheel rear",
      main: 1,
      hooks: [],
      order: 3,
      group: "wheels",
      positions: ["rear"],
    },
    {
      id: 52,
      name: "Wheel front disc",
      main: 50,
      hooks: [],
      order: 4,
      group: "wheels",
      positions: ["front"],
    },
    {
      id: 9999,
      name: "Mystery Part",
      main: 9999,
      hooks: [],
      order: 99,
      group: undefined,
      positions: [],
    },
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
      id: 21,
      name: "light",
      main: 1,
      hooks: [1],
      order: 21,
      group: "Light",
      positions: ["front", "rear"],
    },
    {
      id: 22,
      name: "bulb",
      main: 1,
      hooks: [21],
      order: 22,
      group: "Light",
      positions: ["front", "rear"],
    },
  ];
}

function actTypes(): any[] {
  return [
    { id: 301, name: "Ride", gear_type: 1 },
    { id: 302, name: "Wheel Ride", gear_type: 50 },
  ];
}

async function loadTypes() {
  const fetchMock = vi.fn();
  fetchMock
    .mockResolvedValueOnce(resp(partTypes()))
    .mockResolvedValueOnce(resp(actTypes()));
  vi.stubGlobal("fetch", fetchMock);
  await getTypes();
}

describe("getTypes", () => {
  it("fetches part and activity types and populates the types map", async () => {
    await loadTypes();
    const t = types as Map<Type>;
    expect(t[1]).toBeInstanceOf(Type);
    expect(t[1].name).toBe("Bike");
    expect(t[50].name).toBe("Wheel front");
    expect(t[51].name).toBe("Wheel rear");
  });

  it("attaches activity types to the matching part type", async () => {
    await loadTypes();
    const t = types as Map<Type>;
    expect(t[1].acts).toHaveLength(1);
    expect(t[1].acts[0].id).toBe(301);
    expect(t[50].acts).toHaveLength(1);
    expect(t[50].acts[0].id).toBe(302);
  });

  it("sets the category to type 1", async () => {
    await loadTypes();
    const cat = getCategory();
    expect(cat?.id).toBe(1);
    expect(cat?.name).toBe("Bike");
  });
});

// The doors read the module state objects in their bodies (#383); seed the
// world and reset it between tests.
function reset() {
  activities.setMap([]);
  parts.setMap([]);
}

describe("Type.activities", () => {
  beforeEach(reset);

  it("returns activities matching the type's acts, sorted by start desc", async () => {
    await loadTypes();
    const t = types as Map<Type>;
    activities.setMap([
      new Activity({
        id: 1,
        what: 301,
        start: "2024-01-01T00:00:00Z",
        gear: null,
        name: "A",
      }),
      new Activity({
        id: 2,
        what: 301,
        start: "2024-06-01T00:00:00Z",
        gear: null,
        name: "B",
      }),
      new Activity({
        id: 3,
        what: 302,
        start: "2024-03-01T00:00:00Z",
        gear: null,
        name: "C",
      }),
    ]);
    const res = t[1].activities();
    expect(res.map((a) => a.id)).toEqual([2, 1]);
  });
});

describe("Type.parts", () => {
  beforeEach(reset);

  it("returns parts with matching what, sorted by last_used desc", async () => {
    await loadTypes();
    const t = types as Map<Type>;
    parts.setMap([
      new Part({
        id: 1,
        what: 50,
        last_used: "2024-01-01T00:00:00Z",
        name: "A",
        owner: 1,
        purchase: "2023-01-01T00:00:00Z",
        usage: "u1",
      }),
      new Part({
        id: 2,
        what: 50,
        last_used: "2024-06-01T00:00:00Z",
        name: "B",
        owner: 1,
        purchase: "2023-01-01T00:00:00Z",
        usage: "u1",
      }),
      new Part({
        id: 3,
        what: 51,
        last_used: "2024-03-01T00:00:00Z",
        name: "C",
        owner: 1,
        purchase: "2023-01-01T00:00:00Z",
        usage: "u1",
      }),
    ]);
    const res = t[50].parts();
    expect(res.map((p) => p.id)).toEqual([2, 1]);
  });
});

describe("Type.localizedName", () => {
  it("falls back to the raw name when no key exists", async () => {
    await loadTypes();
    const t = types as Map<Type>;
    expect(t[9999].localizedName()).toBe("Mystery Part");
  });
});

describe("Type.human_name", () => {
  it("returns localizedName without a position", async () => {
    await loadTypes();
    const t = types as Map<Type>;
    expect(t[50].human_name()).toBe(t[50].localizedName());
  });
});

describe("Type.positions", () => {
  it("reads the declared positions of a positioned type", async () => {
    await loadTypes();
    const t = types as Map<Type>;
    expect(t[21].positions).toEqual(["front", "rear"]);
  });

  it("reads the declared positions of the bulb type", async () => {
    await loadTypes();
    const t = types as Map<Type>;
    expect(t[22].positions).toEqual(["front", "rear"]);
  });

  it("carries no slot set for a gear type", async () => {
    await loadTypes();
    const t = types as Map<Type>;
    expect(t[1].positions).toEqual([]);
  });

  it("defaults to no positions when the field is absent", () => {
    expect(
      new Type({ id: 1, name: "X", main: 1, hooks: [], order: 1 }).positions,
    ).toEqual([]);
  });
});

describe("Type.labelWithPosition", () => {
  it("composes 'front bulb' for a bulb with front position", async () => {
    await loadTypes();
    const t = types as Map<Type>;
    expect(t[22].labelWithPosition("front")).toBe("front bulb");
  });

  it("composes 'rear bulb' for a bulb with rear position", async () => {
    await loadTypes();
    const t = types as Map<Type>;
    expect(t[22].labelWithPosition("rear")).toBe("rear bulb");
  });

  it("composes 'front brake pad' for the positioned brake pad", async () => {
    await loadTypes();
    const t = types as Map<Type>;
    expect(t[6].labelWithPosition("front")).toBe("front brake pad");
  });

  it("composes 'rear brake pad' for the positioned brake pad", async () => {
    await loadTypes();
    const t = types as Map<Type>;
    expect(t[6].labelWithPosition("rear")).toBe("rear brake pad");
  });

  it("returns the plain name for the single slot", async () => {
    await loadTypes();
    const t = types as Map<Type>;
    expect(t[9999].labelWithPosition("single")).toBe("Mystery Part");
  });

  it("returns the plain name for a single-slot type: the slot is in the name", async () => {
    await loadTypes();
    const t = types as Map<Type>;
    expect(t[50].labelWithPosition("front")).toBe("Wheel front");
    expect(t[51].labelWithPosition("rear")).toBe("Wheel rear");
  });
});

describe("Type.human_name with a position", () => {
  it("composes the positioned label from the mounting position", async () => {
    await loadTypes();
    const t = types as Map<Type>;
    expect(t[6].human_name("front")).toBe("front brake pad");
    expect(t[6].human_name("rear")).toBe("rear brake pad");
  });

  it("falls back to the plain name for a type with no position", async () => {
    await loadTypes();
    const t = types as Map<Type>;
    expect(t[7].human_name()).toBe("brake");
    expect(t[6].human_name()).toBe("brake pad");
  });

  it("does not prefix a single-slot type: the slot is in the name", async () => {
    await loadTypes();
    const t = types as Map<Type>;
    expect(t[50].human_name("front")).toBe("Wheel front");
    expect(t[51].human_name("rear")).toBe("Wheel rear");
  });
});

describe("localizePosition", () => {
  it("translates the single slot", () => {
    expect(localizePosition("single")).toBe("single");
  });
});

describe("Type.subtypes", () => {
  it("returns types where main == this.id, sorted by order", async () => {
    await loadTypes();
    const t = types as Map<Type>;
    const subs = t[50].subtypes();
    expect(subs.map((s) => s.id)).toEqual([52]);
    expect(subs[0].name).toBe("Wheel front disc");
  });
});

describe("Type.is_hook", () => {
  it("returns true if any type includes this id in its hooks", async () => {
    await loadTypes();
    const t = types as Map<Type>;
    // type 1 has hooks [1, 2], so type 1 is a hook
    expect(t[1].is_hook()).toBe(true);
    // type 9999 is not referenced by any type's hooks
    expect(t[9999].is_hook()).toBe(false);
  });
});
