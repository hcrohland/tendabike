import { describe, expect, it, vi, beforeEach } from "vitest";
import { Activity, activities, importValues } from "./activity";
import { Part } from "./part";
import type { Map } from "./mapable.svelte";
import { resp, stubFetch, summary } from "../test/helpers";

function actData(overrides: Partial<any> = {}): any {
  return {
    id: "strava:100",
    user_id: 1,
    what: 301,
    name: "Morning Ride",
    start: "2024-05-01T08:00:00Z",
    gear: 5,
    climb: 100,
    descend: 80,
    distance: 25000,
    time: 3600,
    duration: 3600,
    energy: 2000,
    device_name: "Garmin",
    ...overrides,
  };
}

function partData(overrides: Partial<any> = {}): any {
  return {
    id: 5,
    owner: 1,
    what: 1,
    name: "Bike A",
    vendor: "",
    model: "",
    purchase: "2023-01-01T00:00:00Z",
    last_used: "2024-01-01T00:00:00Z",
    disposed_at: null,
    usage: "u1",
    notes: "",
    shop: null,
    ...overrides,
  };
}

// Test-only helpers, moved out of the Activity class; they stay
// pure over their local maps.
function gearLink(act: Activity, parts: Map<Part>) {
  if (act.gear && parts[act.gear]) {
    return parts[act.gear].partLink();
  } else {
    return "-";
  }
}

function gearName(act: Activity, parts: Map<Part>) {
  return act.gear && parts[act.gear] ? parts[act.gear].name : "-";
}

describe("Activity.update", () => {
  let fetchMock: ReturnType<typeof vi.fn>;

  beforeEach(() => {
    activities.setMap([]);
    fetchMock = vi.fn();
    vi.stubGlobal("fetch", fetchMock);
  });

  it("PUTs a one-item vec to /api/activ — the unified update lane", async () => {
    const updated = actData({ id: "strava:100", name: "Updated Ride" });
    const sum = summary({ activities: { "strava:100": updated } });
    fetchMock.mockResolvedValue(resp(sum));
    const a = new Activity(actData({ id: "strava:100" }));
    a.name = "Updated Ride";
    await a.update();
    const [url, option] = fetchMock.mock.calls[0];
    expect(url).toBe("/api/activ");
    expect(option.method).toBe("PUT");
    const body = JSON.parse(option.body);
    // The single-ride edit is a one-item vec: the id rides inside the
    // item, the route carries no path id.
    expect(Array.isArray(body)).toBe(true);
    expect(body).toHaveLength(1);
    expect(body[0].name).toBe("Updated Ride");
    expect(body[0].id).toBe("strava:100");
  });

  it("leaves the activities map to the stream frame", async () => {
    const updated = actData({ id: "strava:100", name: "New Name" });
    const sum = summary({ activities: { "strava:100": updated } });
    fetchMock.mockResolvedValue(resp(sum));
    activities.setMap([actData({ id: "strava:100", name: "Old Name" })]);
    const a = new Activity(actData({ id: "strava:100" }));
    a.name = "New Name";
    await a.update();
    expect(activities["strava:100"].name).toBe("Old Name");
  });
});

describe("importValues", () => {
  let fetchMock: ReturnType<typeof vi.fn>;

  beforeEach(() => {
    activities.setMap([]);
    fetchMock = stubFetch();
  });

  it("PUTs the N matched activities as full objects to /api/activ", async () => {
    fetchMock.mockResolvedValue(resp(summary(), 204));
    await importValues([
      {
        id: "strava:100",
        user_id: 1,
        what: 301,
        name: "Morning Ride",
        start: new Date("2024-05-01T08:00:00Z"),
        utc_offset: 0,
        climb: 250,
      },
      {
        id: "strava:200",
        user_id: 1,
        what: 301,
        name: "Evening Ride",
        start: new Date("2024-05-02T18:00:00Z"),
        utc_offset: 3600,
        climb: 120,
      },
    ]);
    const [url, option] = fetchMock.mock.calls[0];
    expect(url).toBe("/api/activ");
    expect(option.method).toBe("PUT");
    // The commit is the N matched activities as full objects — the vec
    // lane's import shape, ids inside each item.
    expect(JSON.parse(option.body)).toEqual([
      {
        id: "strava:100",
        user_id: 1,
        what: 301,
        name: "Morning Ride",
        start: "2024-05-01T08:00:00.000Z",
        utc_offset: 0,
        climb: 250,
      },
      {
        id: "strava:200",
        user_id: 1,
        what: 301,
        name: "Evening Ride",
        start: "2024-05-02T18:00:00.000Z",
        utc_offset: 3600,
        climb: 120,
      },
    ]);
  });

  it("merges nothing — the update rides the stream frame", async () => {
    const updated = actData({ id: "strava:100", climb: 250 });
    fetchMock.mockResolvedValue(
      resp(summary({ activities: { "strava:100": updated } }), 204),
    );
    activities.setMap([actData({ id: "strava:100", climb: 100 })]);
    await importValues([
      {
        id: "strava:100",
        user_id: 1,
        what: 301,
        name: "Morning Ride",
        start: new Date("2024-05-01T08:00:00Z"),
        utc_offset: 0,
        climb: 250,
      },
    ]);
    expect(activities["strava:100"].climb).toBe(100);
  });
});

describe("Activity.utc_offset", () => {
  it("retains the stored UTC offset carried on the wire start", () => {
    expect(
      new Activity(actData({ start: "2024-05-01T08:00:00+02:00" })).utc_offset,
    ).toBe(2 * 3600);
    expect(
      new Activity(actData({ start: "2024-05-01T08:00:00Z" })).utc_offset,
    ).toBe(0);
    expect(
      new Activity(actData({ start: "2024-05-01T08:00:00-05:00" })).utc_offset,
    ).toBe(-5 * 3600);
  });

  it("keeps the offset when cloned from an instance — the update path", () => {
    const a = new Activity(actData({ start: "2024-05-01T08:00:00+02:00" }));
    expect(new Activity(a).utc_offset).toBe(2 * 3600);
  });
});

describe("Activity.gearLink", () => {
  it("returns the part link when the gear part exists", () => {
    const a = new Activity(actData({ gear: 5 }));
    const part5 = new Part(partData({ id: 5, name: "Bike A" }));
    const partsMap = { 5: part5 } as Map<Part>;
    expect(gearLink(a, partsMap)).toBe(
      `<a href="/part/5" style="text-decoration:none" class="text-reset">Bike A</a>`,
    );
  });

  it("returns '-' when there is no gear", () => {
    const a = new Activity(actData({ gear: null }));
    expect(gearLink(a, {})).toBe("-");
  });

  it("returns '-' when the gear part is not in the map", () => {
    const a = new Activity(actData({ gear: 99 }));
    expect(gearLink(a, {})).toBe("-");
  });
});

describe("Activity.gearName", () => {
  it("returns the part name when the gear part exists", () => {
    const a = new Activity(actData({ gear: 5 }));
    const part5 = new Part(partData({ id: 5, name: "Bike A" }));
    const partsMap = { 5: part5 } as Map<Part>;
    expect(gearName(a, partsMap)).toBe("Bike A");
  });

  it("returns '-' when there is no gear", () => {
    const a = new Activity(actData({ gear: null }));
    expect(gearName(a, {})).toBe("-");
  });

  it("returns '-' when the gear part is not in the map", () => {
    const a = new Activity(actData({ gear: 99 }));
    expect(gearName(a, {})).toBe("-");
  });
});
