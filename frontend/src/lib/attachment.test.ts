/* eslint-disable @typescript-eslint/no-explicit-any -- Test fixtures are
 * deliberately loose wire-shape objects feeding the class constructors.
 * `any` keeps the builders flexible without forcing every caller to cast. */
import { describe, expect, it, vi, beforeEach, afterEach } from "vitest";
import {
  Attachment,
  attachments,
  att_at_hook,
  attachment_for_part,
  mounted_on,
  part_at_hook,
  prev_attach_time,
  default_attach_date,
} from "./attachment";
import { Part, parts } from "./part";
import { Activity, activities } from "./activity";
import { getTypes, types } from "./types.svelte";
import { maxDate } from "./utils";
import { stateValues, type Map } from "./mapable.svelte";
import { resp } from "../test/helpers";

function att(overrides: Partial<any> = {}): Attachment {
  return new Attachment({
    part_id: 1,
    attached: "2023-01-01T00:00:00Z",
    gear: 100,
    hook: 1,
    detached: maxDate.getTime(),
    what: 10,
    name: "part",
    usage: "u1",
    ...overrides,
  });
}

function attMap(...atts: Attachment[]): Map<Attachment> {
  return Object.fromEntries(atts.map((a) => [a.idx, a])) as Map<Attachment>;
}

// Test-only helper, moved out of attachment.ts; it stays
// pure over its local map.
function attacheesForGear(
  gear: number | undefined,
  atts: Map<Attachment>,
  time = new Date(),
) {
  return stateValues(atts).filter(
    (att) => att.gear == gear && att.attached <= time && att.detached > time,
  );
}

describe("Attachment.idx", () => {
  it("is built from part_id and the attached time", () => {
    const a = att({ part_id: 7, attached: "2023-01-01T00:00:00Z" });
    expect(a.idx).toBe(7 + "/" + new Date("2023-01-01T00:00:00Z").getTime());
  });
});

describe("Attachment.isAttached", () => {
  const window = () =>
    att({ attached: "2020-01-01T00:00:00Z", detached: "2022-12-31T00:00:00Z" });

  it("is true within the window", () => {
    expect(window().isAttached(new Date("2021-06-01T00:00:00Z"))).toBe(true);
  });

  it("is true at the exact attached boundary", () => {
    expect(window().isAttached(new Date("2020-01-01T00:00:00Z"))).toBe(true);
  });

  it("is false before the attached time", () => {
    expect(window().isAttached(new Date("2019-06-01T00:00:00Z"))).toBe(false);
  });

  it("is false at the exact detached boundary (exclusive)", () => {
    expect(window().isAttached(new Date("2022-12-31T00:00:00Z"))).toBe(false);
  });

  it("is false after the detached time", () => {
    expect(window().isAttached(new Date("2023-06-01T00:00:00Z"))).toBe(false);
  });

  it("defaults to the current time", () => {
    expect(att().isAttached()).toBe(true);
  });
});

describe("Attachment.isDetached", () => {
  it("is false for a still-attached attachment", () => {
    expect(att().isDetached()).toBe(false);
  });

  it("is true once detached in the past", () => {
    expect(att({ detached: "2022-12-31T00:00:00Z" }).isDetached()).toBe(true);
  });
});

describe("Attachment.fmtTime", () => {
  it("shows a single date while still attached", () => {
    const a = att({ attached: "2023-01-01T00:00:00Z" });
    expect(a.fmtTime()).toBe(
      new Date("2023-01-01T00:00:00Z").toLocaleDateString(navigator.language),
    );
  });

  it("shows a range once detached", () => {
    const a = att({
      attached: "2020-01-01T00:00:00Z",
      detached: "2022-12-31T00:00:00Z",
    });
    const s = new Date("2020-01-01T00:00:00Z").toLocaleDateString(
      navigator.language,
    );
    const e = new Date("2022-12-31T00:00:00Z").toLocaleDateString(
      navigator.language,
    );
    expect(a.fmtTime()).toBe(s + " - " + e);
  });
});

// Load the real bike type names (front wheel / rear wheel / bike) so the
// hook-prefix fallback of `positionLabel` has the registry to read.
async function loadBikeTypes() {
  const fetchMock = vi.fn();
  fetchMock
    .mockResolvedValueOnce(
      resp([
        { id: 1, name: "Bike", main: 1, hooks: [], order: 1, group: null },
        {
          id: 2,
          name: "front wheel",
          main: 1,
          hooks: [1],
          order: 5,
          group: "Wheels",
        },
        {
          id: 5,
          name: "rear wheel",
          main: 1,
          hooks: [1],
          order: 6,
          group: "Wheels",
        },
      ]),
    )
    .mockResolvedValueOnce(resp([]));
  vi.stubGlobal("fetch", fetchMock);
  await getTypes();
}

describe("Attachment.positionLabel", () => {
  it("returns the localized attachment position when set", () => {
    const a = att({ position: "front" });
    expect(a.positionLabel()).toBe("front");
  });

  it("returns the localized rear position", () => {
    const a = att({ position: "rear" });
    expect(a.positionLabel()).toBe("rear");
  });

  it("falls back to the hook type's prefix when no position", async () => {
    await loadBikeTypes();
    const a = att({ hook: 2 });
    expect(a.positionLabel()).toBe("front");
  });

  it("is empty when neither a position nor a hook prefix applies", async () => {
    await loadBikeTypes();
    const a = att({ hook: 1 });
    expect(a.positionLabel()).toBe("");
  });
});

// The doors read the module state objects in their bodies (#387); seed the
// world and reset it between tests.
function reset() {
  activities.setMap([]);
  attachments.setMap([]);
}

describe("Attachment.activities", () => {
  beforeEach(reset);

  it("returns gear-matching activities within the attachment window", () => {
    const a = att({
      attached: "2020-01-01T00:00:00Z",
      detached: "2022-12-31T00:00:00Z",
      gear: 100,
    });
    activities.setMap([
      new Activity({
        id: "strava:1",
        gear: 100,
        start: "2021-06-01T00:00:00Z",
      }),
      new Activity({
        id: "strava:2",
        gear: 100,
        start: "2023-06-01T00:00:00Z",
      }),
      new Activity({
        id: "strava:3",
        gear: 999,
        start: "2021-06-01T00:00:00Z",
      }),
    ]);
    expect(a.activities().map((x) => x.id)).toEqual(["strava:1"]);
  });
});

describe("att_at_hook", () => {
  beforeEach(reset);

  it("returns the currently-attached attachment at a hook", () => {
    const current = att({ part_id: 1, attached: "2023-01-01T00:00:00Z" });
    const old = att({
      part_id: 2,
      attached: "2020-01-01T00:00:00Z",
      detached: "2022-12-31T00:00:00Z",
    });
    attachments.setMap([current, old]);
    // The collection's prep function rebuilds the attachment, so the door
    // returns a value-equal attachment, not the seeded instance.
    expect(att_at_hook(100, 10, 1)).toEqual(current);
  });

  it("returns undefined when nothing is currently attached", () => {
    const old = att({
      part_id: 2,
      attached: "2020-01-01T00:00:00Z",
      detached: "2022-12-31T00:00:00Z",
    });
    attachments.setMap([old]);
    expect(att_at_hook(100, 10, 1)).toBeUndefined();
  });
});

describe("part_at_hook", () => {
  beforeEach(reset);

  it("returns the part id of the attached attachment", () => {
    const current = att({ part_id: 7, attached: "2023-01-01T00:00:00Z" });
    attachments.setMap([current]);
    expect(part_at_hook(100, 10, 1)).toBe(7);
  });

  it("falls back to the gear when nothing matches", () => {
    const current = att({ part_id: 7, attached: "2023-01-01T00:00:00Z" });
    attachments.setMap([current]);
    expect(part_at_hook(100, 99, 1)).toBe(100);
  });
});

describe("att_at_hook position", () => {
  beforeEach(reset);

  it("restricts to the requested position", () => {
    const front = att({ part_id: 7, position: "front" });
    const rear = att({ part_id: 8, position: "rear" });
    attachments.setMap([front, rear]);
    expect(att_at_hook(100, 10, 1, "front")).toEqual(front);
    expect(att_at_hook(100, 10, 1, "rear")).toEqual(rear);
  });

  it("returns undefined when the position has no live attachment", () => {
    attachments.setMap([att({ part_id: 7, position: "front" })]);
    expect(att_at_hook(100, 10, 1, "rear")).toBeUndefined();
  });

  it("matches no position for a non-positioned attachment", () => {
    attachments.setMap([att({ part_id: 7 })]);
    expect(att_at_hook(100, 10, 1, "front")).toBeUndefined();
  });
});

describe("part_at_hook position", () => {
  beforeEach(reset);

  it("returns the part id at the requested position", () => {
    attachments.setMap([
      att({ part_id: 7, position: "front" }),
      att({ part_id: 8, position: "rear" }),
    ]);
    expect(part_at_hook(100, 10, 1, "front")).toBe(7);
    expect(part_at_hook(100, 10, 1, "rear")).toBe(8);
  });

  it("falls back to the gear when the position has no attachment", () => {
    attachments.setMap([att({ part_id: 7, position: "front" })]);
    expect(part_at_hook(100, 10, 1, "rear")).toBe(100);
  });
});

describe("attachment_for_part", () => {
  // The door reads the module state object in its body (#387); seed the
  // world and reset it between tests.
  const a = att({
    part_id: 1,
    attached: "2020-01-01T00:00:00Z",
    detached: "2022-12-31T00:00:00Z",
  });

  beforeEach(() => {
    reset();
    attachments.setMap([a]);
  });

  it("finds the attachment of a part at a time", () => {
    // The collection's prep function rebuilds the attachment, so the door
    // returns a value-equal attachment, not the seeded instance.
    expect(attachment_for_part(1, new Date("2021-06-01T00:00:00Z"))).toEqual(a);
  });

  it("returns undefined if the part was not attached at that time", () => {
    expect(
      attachment_for_part(1, new Date("2019-01-01T00:00:00Z")),
    ).toBeUndefined();
  });

  it("matches only the requested part", () => {
    expect(
      attachment_for_part(999, new Date("2021-06-01T00:00:00Z")),
    ).toBeUndefined();
  });

  it("finds the attachment at the exact attached boundary (inclusive)", () => {
    expect(attachment_for_part(1, new Date("2020-01-01T00:00:00Z"))).toEqual(a);
  });

  it("does not find the attachment at the exact detached boundary (exclusive)", () => {
    expect(
      attachment_for_part(1, new Date("2022-12-31T00:00:00Z")),
    ).toBeUndefined();
  });
});

describe("mounted_on", () => {
  const gear = new Part({
    id: 100,
    owner: 1,
    what: 1,
    name: "Bike",
    purchase: "2023-01-01T00:00:00Z",
    last_used: "2023-01-01T00:00:00Z",
    usage: "u1",
  });
  const a = att({
    part_id: 1,
    attached: "2020-01-01T00:00:00Z",
    detached: "2022-12-31T00:00:00Z",
    gear: 100,
  });

  beforeEach(() => {
    reset();
    parts.setMap([]);
  });

  it("returns the gear the part is attached to at a time", () => {
    parts.setMap([gear]);
    attachments.setMap([a]);
    // The collection's prep function rebuilds the part, so the door returns
    // a value-equal part, not the seeded instance.
    expect(mounted_on(1, new Date("2021-06-01T00:00:00Z"))).toEqual(gear);
  });

  it("returns the gear at the exact attached boundary (inclusive)", () => {
    parts.setMap([gear]);
    attachments.setMap([a]);
    expect(mounted_on(1, new Date("2020-01-01T00:00:00Z"))).toEqual(gear);
  });

  it("returns undefined at the exact detached boundary (exclusive)", () => {
    parts.setMap([gear]);
    attachments.setMap([a]);
    expect(mounted_on(1, new Date("2022-12-31T00:00:00Z"))).toBeUndefined();
  });

  it("returns undefined if the part was not attached at that time", () => {
    parts.setMap([gear]);
    attachments.setMap([a]);
    expect(mounted_on(1, new Date("2019-01-01T00:00:00Z"))).toBeUndefined();
  });

  it("matches only the requested part", () => {
    parts.setMap([gear]);
    attachments.setMap([a]);
    expect(mounted_on(999, new Date("2021-06-01T00:00:00Z"))).toBeUndefined();
  });

  it("returns undefined when the gear is missing from the parts collection", () => {
    attachments.setMap([a]);
    expect(mounted_on(1, new Date("2021-06-01T00:00:00Z"))).toBeUndefined();
  });

  it("returns undefined for an undefined part id", () => {
    parts.setMap([gear]);
    attachments.setMap([a]);
    expect(
      mounted_on(undefined, new Date("2021-06-01T00:00:00Z")),
    ).toBeUndefined();
  });
});

describe("prev_attach_time", () => {
  beforeEach(reset);

  it("returns the latest attach boundary strictly before t", () => {
    attachments.setMap([
      att({ attached: "2023-01-01T00:00:00Z" }), // still attached
    ]);
    expect(
      prev_attach_time(new Date("2023-06-01T00:00:00Z"), undefined, 100, 1, 10),
    ).toEqual(new Date("2023-01-01T00:00:00Z"));
  });

  it("returns the detach boundary of a row that ended before t", () => {
    attachments.setMap([
      att({
        attached: "2023-01-01T00:00:00Z",
        detached: "2023-03-01T00:00:00Z",
      }),
    ]);
    expect(
      prev_attach_time(new Date("2023-06-01T00:00:00Z"), undefined, 100, 1, 10),
    ).toEqual(new Date("2023-03-01T00:00:00Z"));
  });

  it("ignores a boundary exactly at t (strictly before)", () => {
    attachments.setMap([
      att({
        attached: "2023-01-01T00:00:00Z",
        detached: "2023-06-01T00:00:00Z",
      }),
    ]);
    expect(
      prev_attach_time(new Date("2023-06-01T00:00:00Z"), undefined, 100, 1, 10),
    ).toEqual(new Date("2023-01-01T00:00:00Z"));
  });

  it("returns nothing when no boundary is before t", () => {
    attachments.setMap([att({ attached: "2023-06-01T00:00:00Z" })]);
    expect(
      prev_attach_time(new Date("2023-06-01T00:00:00Z"), undefined, 100, 1, 10),
    ).toBeUndefined();
  });

  it("steps through the slot's rows when no part is given", () => {
    attachments.setMap([
      att({
        part_id: 5,
        attached: "2023-01-01T00:00:00Z",
        detached: "2023-03-01T00:00:00Z",
      }),
      att({ part_id: 7, attached: "2023-04-01T00:00:00Z" }),
    ]);
    expect(
      prev_attach_time(new Date("2023-06-01T00:00:00Z"), undefined, 100, 1, 10),
    ).toEqual(new Date("2023-04-01T00:00:00Z"));
  });

  it("takes the latest boundary over both the part's and the slot's rows", () => {
    attachments.setMap([
      att({ part_id: 5, attached: "2023-02-01T00:00:00Z", hook: 2 }),
      att({ part_id: 7, attached: "2023-04-01T00:00:00Z" }),
    ]);
    expect(
      prev_attach_time(new Date("2023-06-01T00:00:00Z"), 5, 100, 1, 10),
    ).toEqual(new Date("2023-04-01T00:00:00Z"));
  });

  it("steps the part's rows even where they lie outside the slot", () => {
    attachments.setMap([
      att({ part_id: 5, attached: "2023-05-01T00:00:00Z", hook: 2 }),
      att({ part_id: 7, attached: "2023-04-01T00:00:00Z" }),
    ]);
    expect(
      prev_attach_time(new Date("2023-06-01T00:00:00Z"), 5, 100, 1, 10),
    ).toEqual(new Date("2023-05-01T00:00:00Z"));
  });

  it("matches the slot by gear, hook and part type", () => {
    attachments.setMap([
      att({ part_id: 5, attached: "2023-02-01T00:00:00Z", gear: 999 }),
      att({ part_id: 6, attached: "2023-03-01T00:00:00Z", hook: 2 }),
      att({ part_id: 7, attached: "2023-04-01T00:00:00Z", what: 99 }),
    ]);
    expect(
      prev_attach_time(new Date("2023-06-01T00:00:00Z"), undefined, 100, 1, 10),
    ).toBeUndefined();
  });

  it("returns nothing for an empty collection", () => {
    expect(
      prev_attach_time(new Date("2023-06-01T00:00:00Z"), undefined, 100, 1, 10),
    ).toBeUndefined();
  });
});

describe("default_attach_date", () => {
  const gear: any = {
    id: 100,
    owner: 1,
    what: 1,
    name: "Bike",
    purchase: "2023-01-01T00:00:00Z",
    last_used: "2023-01-01T00:00:00Z",
    usage: "u1",
  };

  beforeEach(() => {
    reset();
    parts.setMap([gear]);
    vi.useFakeTimers();
    vi.setSystemTime(new Date("2023-06-01T12:00:00Z"));
  });

  afterEach(() => vi.useRealTimers());

  it("returns now when the slot has an attachment row", () => {
    attachments.setMap([att({ attached: "2023-02-01T00:00:00Z" })]);
    expect(default_attach_date(100, 1, 10)).toEqual(
      new Date("2023-06-01T12:00:00Z"),
    );
  });

  it("returns the gear's purchase date when the slot has no row", () => {
    expect(default_attach_date(100, 1, 10)).toEqual(
      new Date("2023-01-01T00:00:00Z"),
    );
  });

  it("does not count rows of a different hook, gear or type", () => {
    attachments.setMap([
      att({ hook: 2 }),
      att({ gear: 999 }),
      att({ what: 99 }),
    ]);
    expect(default_attach_date(100, 1, 10)).toEqual(
      new Date("2023-01-01T00:00:00Z"),
    );
  });

  it("returns the gear's purchase date while the part type is unknown", () => {
    attachments.setMap([att()]);
    expect(default_attach_date(100, undefined, undefined)).toEqual(
      new Date("2023-01-01T00:00:00Z"),
    );
  });

  it("returns now when the gear is missing from the parts collection", () => {
    parts.setMap([]);
    expect(default_attach_date(100, 1, 10)).toEqual(
      new Date("2023-06-01T12:00:00Z"),
    );
  });
});

describe("attacheesForGear", () => {
  it("returns all attachments of a gear at a time", () => {
    const a = att({
      part_id: 1,
      attached: "2020-01-01T00:00:00Z",
      detached: "2022-12-31T00:00:00Z",
      gear: 100,
    });
    const b = att({ part_id: 2, attached: "2021-06-01T00:00:00Z", gear: 100 });
    const res = attacheesForGear(
      100,
      attMap(a, b),
      new Date("2021-09-01T00:00:00Z"),
    );
    expect(res.map((x) => x.part_id).sort()).toEqual([1, 2]);
  });

  it("excludes attachments outside the window", () => {
    const a = att({
      part_id: 1,
      attached: "2020-01-01T00:00:00Z",
      detached: "2022-12-31T00:00:00Z",
      gear: 100,
    });
    expect(
      attacheesForGear(100, attMap(a), new Date("2023-06-01T00:00:00Z")),
    ).toEqual([]);
  });

  it("includes an attachment at the exact attached boundary (inclusive)", () => {
    const a = att({
      part_id: 1,
      attached: "2020-01-01T00:00:00Z",
      detached: "2022-12-31T00:00:00Z",
      gear: 100,
    });
    expect(
      attacheesForGear(100, attMap(a), new Date("2020-01-01T00:00:00Z")),
    ).toEqual([a]);
  });

  it("excludes an attachment at the exact detached boundary (exclusive)", () => {
    const a = att({
      part_id: 1,
      attached: "2020-01-01T00:00:00Z",
      detached: "2022-12-31T00:00:00Z",
      gear: 100,
    });
    expect(
      attacheesForGear(100, attMap(a), new Date("2022-12-31T00:00:00Z")),
    ).toEqual([]);
  });
});
