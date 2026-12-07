/* eslint-disable @typescript-eslint/no-explicit-any -- Test fixtures are
 * deliberately loose wire-shape objects feeding the class constructors.
 * `any` keeps the builders flexible without forcing every caller to cast. */
import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  partForPlanGear,
  duesForPlans,
  gearsForPlan,
  alertCounts,
  alertForPlan,
  plans,
  plansForPart,
  plansForAssembly,
  planCmp,
  isTemplate,
  localizeLimitKey,
  ServicePlan,
  type limit_keys,
} from "./serviceplan";
import { Part, parts } from "./part";
import { Attachment, attachments } from "./attachment";
import { Service, services } from "./service";
import { Usage, usages } from "./usage";
import { getTypes } from "./types.svelte";
import { maxDate } from "./utils";
import { att as attBase, resp, usage } from "../test/helpers";

const wheelType = {
  id: 10,
  name: "Wheel front",
  main: 10,
  hooks: [30, 31],
  order: 2,
  group: "wheels",
  positions: ["front", "rear"],
};

// Assembly-walk fixture: the bike assembles wheels as a subtype of it. A
// gear carries no slot set — it is never attached.
const bikeType = {
  id: 1,
  name: "Bike",
  main: 1,
  hooks: [1, 2],
  order: 1,
  group: "gear",
  positions: [],
};
const wheelAsmType = { ...wheelType, main: 1 };

// Door test suite for the new public surface of serviceplan.ts.
// The plan/part fixture helpers are copied from serviceplan.test.ts on
// purpose: importing that file would re-run its describes. The rest (usage,
// resp, the Attachment fixture) is shared from test/helpers (a non-test
// module, safe to import).

function plan(overrides: Partial<any> = {}): ServicePlan {
  return new ServicePlan({
    id: "P1",
    part: 100,
    what: 10,
    name: "Plan",
    ...overrides,
  });
}

function part(overrides: Partial<any> = {}): Part {
  return new Part({
    id: 5,
    owner: 1,
    what: 10,
    name: "Wheel",
    purchase: "2023-01-01T00:00:00Z",
    last_used: "2023-01-01T00:00:00Z",
    usage: "u1",
    ...overrides,
  });
}

// The shared Attachment fixture, with this suite's part id (7).
function att(overrides: Partial<any> = {}): Attachment {
  return attBase({ part_id: 7, ...overrides });
}

/** Populate the live `types` binding by stubbing fetch and calling
 * getTypes() (the module binding is not assignable from a test file).
 */
async function loadTypes(partTypes: any[]) {
  const fetchMock = vi.fn();
  fetchMock
    .mockResolvedValueOnce(resp(partTypes))
    .mockResolvedValueOnce(resp([]));
  vi.stubGlobal("fetch", fetchMock);
  await getTypes();
}

function svc(overrides: Partial<any> = {}): Service {
  return new Service({
    id: "S1",
    part_id: 5,
    time: "2023-01-01T00:00:00Z",
    redone: "2023-01-01T00:00:00Z",
    name: "Service",
    notes: "",
    usage: "u1",
    successor: null,
    plans: [],
    ...overrides,
  });
}

describe("partForPlanGear", () => {
  const part7 = part({ id: 7 });
  const part100 = part({ id: 100 });

  beforeEach(() => {
    parts.setMap([]);
    attachments.setMap([]);
  });

  // The collection's prep function rebuilds the part, so the door returns
  // a value-equal part, not the seeded instance.
  it("resolves the attached part at the slot", () => {
    parts.setMap([part7, part100]);
    attachments.setMap([att()]);
    const res = partForPlanGear(plan({ part: 100, what: 10 }));
    expect(res).toEqual(part7);
  });

  it("falls back to the gear part when nothing is attached", () => {
    parts.setMap([part7, part100]);
    const res = partForPlanGear(plan({ part: 100, what: 10 }));
    expect(res).toEqual(part100);
  });

  it("prefers the explicit gear over the plan's part", () => {
    parts.setMap([part7, part100]);
    const res = partForPlanGear(plan({ part: 100, what: 10 }), 7);
    expect(res).toEqual(part7);
  });

  it("returns null when there is no part", () => {
    expect(partForPlanGear(plan({ part: null }))).toBeNull();
  });
});

describe("duesForPlans", () => {
  const p = part({ id: 5, what: 10, usage: "u_now" });
  const u_prev = usage("u_prev", {
    count: 2,
    distance: 1000,
    climb: 10,
    descend: 5,
    time: 3600,
    energy: 100,
  });
  const u_now = usage("u_now", {
    count: 4,
    distance: 40000,
    climb: 40,
    descend: 20,
    time: 18000,
    energy: 1000,
  });

  // The door, due_for and plan.services read the module state objects in
  // their bodies; seed the world and reset it between tests.
  beforeEach(() => {
    services.setMap([]);
    usages.setMap([]);
  });

  it("subtracts usage since the last service", () => {
    const pln = plan({
      what: 10,
      km: "100",
      rides: "10",
      climb: "50",
      descend: "20",
      kJ: "1000",
      hours: "5",
    });
    const service = svc({
      id: "S1",
      usage: "u_prev",
      time: "2024-01-01T00:00:00Z",
      plans: ["P1"],
    });
    services.setMap([service]);
    usages.setMap([u_prev, u_now]);
    expect(duesForPlans(p, [pln])).toEqual({
      rides: { due: 8, plan: 10, severity: "ok" },
      hours: { due: 1, plan: 5, severity: "ok" },
      km: { due: 61, plan: 100, severity: "ok" },
      climb: { due: 20, plan: 50, severity: "ok" },
      descend: { due: 5, plan: 20, severity: "ok" },
      kJ: { due: 100, plan: 1000, severity: "ok" },
    });
  });

  it("uses the full usage when there is no service", () => {
    const pln = plan({ what: 10, km: "100", rides: "10" });
    usages.setMap([u_prev, u_now]);
    expect(duesForPlans(p, [pln])).toEqual({
      rides: { due: 6, plan: 10, severity: "ok" },
      km: { due: 60, plan: 100, severity: "ok" },
    });
  });

  it("tracks the plan with the smallest due per limit", () => {
    const a = plan({ id: "A", what: 10, km: "200" });
    const b = plan({ id: "B", what: 10, km: "100" });
    usages.setMap([u_prev, u_now]);
    expect(duesForPlans(p, [a, b])).toEqual({
      km: { due: 60, plan: 100, severity: "ok" },
    });
  });

  // The per-limit severity verdict: the thresholds the badge used to
  // re-derive itself, asserted through the door.
  const kmOnly = (distance: number) => {
    usages.setMap([usage("u_now", { distance })]);
    return duesForPlans(p, [plan({ what: 10, km: "100" })]).km!;
  };

  it("marks the verdict 'alert' when the remaining is negative", () => {
    expect(kmOnly(110000)).toEqual({ due: -10, plan: 100, severity: "alert" });
  });

  it("marks the verdict 'warn' when the remaining is within 5% of the limit", () => {
    expect(kmOnly(98000)).toEqual({ due: 2, plan: 100, severity: "warn" });
  });

  it("marks the verdict 'ok' exactly at the 5% edge", () => {
    expect(kmOnly(95000)).toEqual({ due: 5, plan: 100, severity: "ok" });
  });

  it("marks zero remaining 'warn' (the badge's behaviour)", () => {
    expect(kmOnly(100000)).toEqual({ due: 0, plan: 100, severity: "warn" });
  });

  it("marks the verdict 'ok' when the remaining is above the band", () => {
    expect(kmOnly(50000)).toEqual({ due: 50, plan: 100, severity: "ok" });
  });

  it("returns an empty object when nothing is due", () => {
    const a = plan({ what: 99, km: "100" });
    usages.setMap([u_prev, u_now]);
    expect(duesForPlans(p, [a])).toEqual({});
  });

  it("returns an empty object when the part type differs", () => {
    usages.setMap([u_prev, u_now]);
    expect(duesForPlans(part({ what: 99 }), [plan({ km: "100" })])).toEqual({});
  });

  it("returns an empty object for a null part", () => {
    usages.setMap([u_prev, u_now]);
    expect(duesForPlans(null, [plan({ km: "100" })])).toEqual({});
  });

  // A snoozed (part, plan) shows its limits extended by the part's
  // accumulated fraction; the severity scan consumes the extended due values,
  // so a snoozed overdue part drops out of alert.
  const snoozedKm = (distance: number, f: number) => {
    usages.setMap([usage("u_now", { distance })]);
    return duesForPlans(p, [plan({ what: 10, km: "100", snoozes: { 5: f } })])
      .km!;
  };

  it("extends the due value of every active limit by the snooze fraction", () => {
    // limit 100 × (1 + 0.5) = 150; 40 km used → 110 remain
    expect(snoozedKm(40000, 0.5)).toEqual({
      due: 110,
      plan: 150,
      severity: "ok",
    });
  });

  it("drops a snoozed overdue part out of alert", () => {
    // 110 km used on a km-100 limit: no snooze → -10 (alert); 0.5 → 40 (ok)
    expect(snoozedKm(110000, 0)).toEqual({
      due: -10,
      plan: 100,
      severity: "alert",
    });
    expect(snoozedKm(110000, 0.5)).toEqual({
      due: 40,
      plan: 150,
      severity: "ok",
    });
  });

  it("computes exactly as before when the part has no snooze", () => {
    // a snooze for a different part leaves this part untouched
    usages.setMap([usage("u_now", { distance: 110000 })]);
    expect(
      duesForPlans(p, [plan({ what: 10, km: "100", snoozes: { 99: 0.5 } })])
        .km!,
    ).toEqual({ due: -10, plan: 100, severity: "alert" });
  });
});

// Due-ness reads wire usages: the backend's Usage struct carries no
// duration field, so the JSON has none either and the period delta (sub)
// keeps the duration falsy — the metrics door's time→duration fallback can
// never fire on this path, and flooring its hours/km equals flooring the
// raw values. Pinned here so the conversion site cannot shift a due-ness
// value (ADR-0002; the due_for doc records the same reasoning).
describe("due_for on wire-shaped usage", () => {
  const p = part({ id: 5, what: 10, usage: "u_now" });

  beforeEach(() => {
    services.setMap([]);
    usages.setMap([]);
  });

  // The wire shape of a usage: no duration field — it reads as undefined.
  function wireUsage(id: string, o: Partial<any> = {}) {
    return new Usage({
      id,
      count: 0,
      climb: 0,
      descend: 0,
      distance: 0,
      time: 0,
      energy: 0,
      ...o,
    });
  }

  it("floors the raw hours and km for a usage with time", () => {
    usages.setMap([wireUsage("u_now", { time: 5400, distance: 2500 })]);
    expect(
      duesForPlans(p, [plan({ what: 10, hours: "10", km: "10" })]),
    ).toEqual({
      // floor(5400/3600) = 1 hour, floor(2500/1000) = 2 km used
      hours: { due: 9, plan: 10, severity: "ok" },
      km: { due: 8, plan: 10, severity: "ok" },
    });
  });

  it("keeps the full limit for a zero-time usage (no duration to fall back to)", () => {
    usages.setMap([wireUsage("u_now")]);
    expect(
      duesForPlans(p, [plan({ what: 10, hours: "10", km: "10" })]),
    ).toEqual({
      hours: { due: 10, plan: 10, severity: "ok" },
      km: { due: 10, plan: 10, severity: "ok" },
    });
  });
});

describe("gearsForPlan", () => {
  // The door and its helper read the module state objects in their bodies;
  // seed the world and reset it between tests.
  beforeEach(() => {
    parts.setMap([]);
    attachments.setMap([]);
    plans.setMap([]);
  });

  it("resolves a specific plan to its own part", () => {
    const p5 = part({ id: 5 });
    const pln = plan({ id: "P1", part: 5, what: 10 });
    parts.setMap([p5]);
    plans.setMap([pln]);
    expect(gearsForPlan(pln)).toEqual([p5]);
  });

  it("resolves a generic plan to all active parts of the type", async () => {
    await loadTypes([wheelType]);
    const p5 = part({ id: 5, what: 10 });
    const p7 = part({ id: 7, what: 10 });
    const G = plan({ id: "G", part: null, what: 10, km: "100" });
    parts.setMap([p5, p7]);
    plans.setMap([G]);
    // The door returns record order (the state proxy enumerates a
    // deleted-and-re-added key at its first-creation slot); the set of gears
    // is the contract, so compare the ids sorted.
    expect(
      gearsForPlan(G)
        .map((p) => p.id!)
        .sort((a, b) => a - b),
    ).toEqual([5, 7]);
  });

  it("excludes disposed parts", async () => {
    await loadTypes([wheelType]);
    const p5 = part({ id: 5, what: 10, disposed_at: "2024-01-01T00:00:00Z" });
    const p7 = part({ id: 7, what: 10 });
    const G = plan({ id: "G", part: null, what: 10, km: "100" });
    parts.setMap([p5, p7]);
    plans.setMap([G]);
    expect(gearsForPlan(G)).toEqual([p7]);
  });

  it("excludes parts covered by a dedicated plan", async () => {
    await loadTypes([wheelType]);
    const p5 = part({ id: 5, what: 10, usage: "u5" });
    const p7 = part({ id: 7, what: 10, usage: "u7" });
    const a = att({ part_id: 7, gear: 5, what: 10 });
    const G = plan({ id: "G", part: null, what: 10, km: "100" });
    const P7 = plan({ id: "P7", part: 7, what: 10, km: "10" });
    parts.setMap([p5, p7]);
    attachments.setMap([a]);
    plans.setMap([G, P7]);
    expect(gearsForPlan(G)).toEqual([p7]);
  });

  it("excludes a gear with no attachment when a gear-level plan of the same slot exists", async () => {
    await loadTypes([bikeType, wheelAsmType]);
    const p5 = part({ id: 5, what: 1 });
    const G = plan({ id: "G", part: null, what: 10, km: "100" });
    // a gear-level plan for the wheel slot on the bike
    const GL = plan({ id: "GL", part: 5, what: 10, km: "100" });
    parts.setMap([p5]);
    plans.setMap([G, GL]);
    expect(gearsForPlan(G)).toEqual([]);
  });

  it("keeps a gear with no attachment when only a part-specific plan exists", async () => {
    await loadTypes([bikeType, wheelAsmType]);
    const p5 = part({ id: 5, what: 1 });
    const G = plan({ id: "G", part: null, what: 10, km: "100" });
    // a part-specific plan for the bike itself does not cover the gear's
    // empty wheel slot
    const P5 = plan({ id: "P5", part: 5, what: 1, km: "10" });
    parts.setMap([p5]);
    plans.setMap([G, P5]);
    expect(gearsForPlan(G)).toEqual([p5]);
  });
});

describe("alertCounts", () => {
  const p = part({ id: 5, what: 10, usage: "u_now" });

  // Seed the module state objects with the same world the arguments model:
  // partForPlanGear, gearsForPlan, plan.services and alertForPlan read them in
  // their bodies (issues #371/#372/#374).
  beforeEach(() => {
    parts.setMap([p]);
    attachments.setMap([]);
    plans.setMap([]);
    services.setMap([]);
    usages.setMap([]);
  });

  it("counts 'warn' when the due value is close to zero", () => {
    usages.setMap([usage("u_now", { distance: 97000 })]);
    expect(alertCounts([plan({ part: 5, what: 10, km: "100" })])).toEqual({
      warn: 1,
      alert: 0,
    });
  });

  it("counts 'alert' when the due value is negative", () => {
    usages.setMap([usage("u_now", { distance: 110000 })]);
    expect(alertCounts([plan({ part: 5, what: 10, km: "100" })])).toEqual({
      warn: 0,
      alert: 1,
    });
  });

  it("does not count a zero-remaining limit (the scan's zero guard)", () => {
    usages.setMap([usage("u_now", { distance: 100000 })]);
    expect(alertCounts([plan({ part: 5, what: 10, km: "100" })])).toEqual({
      warn: 0,
      alert: 0,
    });
  });

  it("counts nothing when the service is not due soon", () => {
    usages.setMap([usage("u_now", { distance: 50000 })]);
    expect(alertCounts([plan({ part: 5, what: 10, km: "100" })])).toEqual({
      warn: 0,
      alert: 0,
    });
  });

  it("counts nothing when the part does not match", () => {
    usages.setMap([usage("u_now", { distance: 97000 })]);
    expect(alertCounts([plan({ part: 5, what: 99, km: "100" })])).toEqual({
      warn: 0,
      alert: 0,
    });
  });

  it("does not count parts covered by a dedicated plan", async () => {
    await loadTypes([wheelType]);
    const p5 = part({ id: 5, what: 10, usage: "u5" });
    const p7 = part({ id: 7, what: 10, usage: "u7" });
    usages.setMap([
      usage("u5", { distance: 97000 }),
      usage("u7", { distance: 97000 }),
    ]);
    const a = att({ part_id: 7, gear: 5, what: 10 });
    const G = plan({ id: "G", part: null, what: 10, km: "100" });
    const P7 = plan({ id: "P7", part: 7, what: 10, km: "10" });
    parts.setMap([p5, p7]);
    attachments.setMap([a]);
    plans.setMap([G, P7]);
    expect(alertCounts([G, P7])).toEqual({ warn: 1, alert: 1 });
  });

  it("a snoozed overdue part drops out of alert", () => {
    // 110 km used on a km-100 limit: alert without snooze, ok with a 0.5 snooze
    usages.setMap([usage("u_now", { distance: 110000 })]);
    expect(alertCounts([plan({ part: 5, what: 10, km: "100" })])).toEqual({
      warn: 0,
      alert: 1,
    });
    expect(
      alertCounts([
        plan({ part: 5, what: 10, km: "100", snoozes: { 5: 0.5 } }),
      ]),
    ).toEqual({ warn: 0, alert: 0 });
  });
});

describe("alertForPlan", () => {
  // The severity of one (part, plan) pair: the same rule alertCounts folds
  // over many, exposed for the callers that render a single pair (the
  // plan row's action gating).
  const p = part({ id: 5, what: 10, usage: "u_now" });

  beforeEach(() => {
    services.setMap([]);
    usages.setMap([]);
  });

  const km = (distance: number, overrides: Partial<any> = {}) => {
    usages.setMap([usage("u_now", { distance })]);
    return alertForPlan(
      plan({ part: 5, what: 10, km: "100", ...overrides }),
      p,
      undefined,
    );
  };

  it("is 'alert' when the due value is negative", () => {
    expect(km(110000)).toBe("alert");
  });

  it("is 'warn' when the due value is within the band", () => {
    expect(km(98000)).toBe("warn");
  });

  it("is '' when the due value is above the band", () => {
    expect(km(50000)).toBe("");
  });

  it("is '' when the part has no active limit", () => {
    usages.setMap([usage("u_now", { distance: 50000 })]);
    expect(alertForPlan(plan({ part: 5, what: 10 }), p, undefined)).toBe("");
  });

  it("reports the severity of the snoozed due values", () => {
    // 110 km used on a km-100 limit: alert without snooze, ok with 0.5
    expect(km(110000)).toBe("alert");
    expect(km(110000, { snoozes: { 5: 0.5 } })).toBe("");
  });
});

describe("plansForPart", () => {
  // The walk helpers read the module state objects in their bodies (issue
  // #373); seed the world and reset it between tests.
  beforeEach(() => {
    plans.setMap([]);
    attachments.setMap([]);
    parts.setMap([]);
  });

  it("returns the part's own plans when it is not attached", () => {
    parts.setMap([part({ id: 5 })]);
    plans.setMap([
      plan({ id: "P1", part: 5 }),
      // a gear-level plan for a slot of a subtype on the part
      plan({ id: "P2", part: 5, what: 20, position: "front" }),
      plan({ id: "P3", part: 99 }),
    ]);
    const res = plansForPart(5);
    expect(res.map((p) => p.id)).toEqual(["P1"]);
  });

  it("returns specific and gear-level plans for an attached part", () => {
    plans.setMap([
      plan({ id: "P1", part: 7 }),
      // a gear-level plan for the slot on the gear
      plan({ id: "P2", part: 100, what: 10, position: "front" }),
      plan({ id: "P3", part: 99, what: 10, position: "front" }),
    ]);
    attachments.setMap([att({ position: "front" })]);
    const res = plansForPart(7);
    expect(res.map((p) => p.id)).toEqual(["P1", "P2"]);
  });

  it("maps generic null-part plans onto the attached part", () => {
    const generic = plan({ id: "P1", part: null, what: 10, km: "100" });
    plans.setMap([
      generic,
      // a generic plan for the other slot of the type
      plan({ id: "P2", part: null, what: 10, position: "rear" }),
      plan({ id: "P3", part: null, what: 20 }),
      plan({ id: "P4", part: 99, what: 10 }),
    ]);
    attachments.setMap([att({ position: "front" })]);
    const res = plansForPart(7);
    expect(res).toHaveLength(1);
    expect(res[0].part).toBe(7);
    expect(res[0].what).toBe(10);
    expect(res[0].position).toBeNull();
    expect(res[0]).not.toBe(generic);
  });

  it("treats a not-yet-attached part as unattached at the given time", () => {
    parts.setMap([part({ id: 5 })]);
    plans.setMap([plan({ id: "P1", part: 5 })]);
    attachments.setMap([
      att({
        part_id: 5,
        attached: "2030-01-01T00:00:00Z",
        detached: maxDate.getTime(),
      }),
    ]);
    const res = plansForPart(5, new Date("2029-01-01T00:00:00Z"));
    expect(res.map((p) => p.id)).toEqual(["P1"]);
  });
});

describe("plansForAssembly", () => {
  // The walk helpers read the module state objects in their bodies (issue
  // #373); seed the world and reset it between tests.
  beforeEach(() => {
    plans.setMap([]);
    attachments.setMap([]);
    parts.setMap([]);
  });

  it("returns the gear's own plans plus the plans of attached parts", async () => {
    await loadTypes([bikeType, wheelAsmType]);
    const bike = part({ id: 100, what: 1 });
    parts.setMap([bike]);
    attachments.setMap([
      att({ part_id: 5, gear: 100, what: 10, position: "front" }),
    ]);
    const P1 = plan({ id: "P1", part: 100, what: 1, km: "100" });
    const P2 = plan({ id: "P2", part: 5, what: 10, km: "100" });
    const P3 = plan({
      id: "P3",
      part: 100,
      what: 10,
      position: "front",
      km: "100",
    });
    const P4 = plan({
      id: "P4",
      part: null,
      what: 10,
      position: "front",
      km: "100",
    });
    const P5 = plan({
      id: "P5",
      part: null,
      what: 10,
      position: "rear",
      km: "100",
    });
    plans.setMap([P1, P2, P3, P4, P5]);
    const res = plansForAssembly(bike);
    // P2 (specific) and P3 (gear-level) beat the generic P4 at the front
    // slot; P5 (generic at the rear slot) is mapped onto the bike.
    expect(res.map((p) => p.id)).toEqual(["P1", "P2", "P3", "P5"]);
  });

  it("degenerates to the part's own plans for a component part", async () => {
    await loadTypes([bikeType, wheelAsmType]);
    const wheel = part({ id: 5, what: 10 });
    parts.setMap([wheel]);
    attachments.setMap([
      att({ part_id: 5, gear: 100, what: 10, position: "front" }),
    ]);
    const P2 = plan({ id: "P2", part: 5, what: 10, km: "100" });
    plans.setMap([P2]);
    const res = plansForAssembly(wheel);
    expect(res.map((p) => p.id)).toEqual(["P2"]);
  });

  it("walks subtype slots in the type's listed order (unsorted)", async () => {
    await loadTypes([
      bikeType,
      { ...wheelAsmType, positions: ["rear", "front"] },
    ]);
    const bike = part({ id: 100, what: 1 });
    parts.setMap([bike]);
    const P1 = plan({ id: "P1", part: 100, what: 1, km: "100" });
    const P4 = plan({
      id: "P4",
      part: null,
      what: 10,
      position: "rear",
      km: "100",
    });
    const P3 = plan({
      id: "P3",
      part: null,
      what: 10,
      position: "front",
      km: "100",
    });
    // The walk visits the type's slots in the listed order: the bike's own
    // plan (P1), then the rear slot (P4), then the front slot (P3). The
    // door no longer sorts; ordering is the caller's job (see planCmp).
    plans.setMap([P1, P4, P3]);
    const res = plansForAssembly(bike);
    expect(res.map((p) => p.id)).toEqual(["P1", "P4", "P3"]);
  });
});

// Plan matching and the badge honor the position of positioned types: a
// positioned plan targets only its position, a position-less plan covers
// every attached position. The fixture is the verified repro: a bike
// carrying a front pad (warn band) and a rear pad (ok), plus generic pad
// plans.
describe("positioned plans", () => {
  const posBikeType = {
    id: 1,
    name: "Bike",
    main: 1,
    hooks: [1, 2],
    order: 1,
    group: "gear",
    positions: [],
  };
  const posWheelType = {
    id: 30,
    name: "Wheel",
    main: 1,
    hooks: [1],
    order: 2,
    group: "wheels",
    positions: ["front", "rear"],
  };
  const posPadType = {
    id: 21,
    name: "Brake pad",
    main: 1,
    hooks: [30],
    order: 3,
    group: "brakes",
    positions: ["front", "rear"],
  };

  function padData(id: number, name: string, usageId: string) {
    return {
      id,
      owner: 1,
      what: 21,
      name,
      purchase: "2023-01-01T00:00:00Z",
      last_used: "2024-01-01T00:00:00Z",
      usage: usageId,
      disposed_at: null,
      shop: null,
    };
  }

  function bikePart() {
    return new Part({
      id: 100,
      owner: 1,
      what: 1,
      name: "Bike",
      purchase: "2023-01-01T00:00:00Z",
      last_used: "2024-01-01T00:00:00Z",
      usage: "ub",
      disposed_at: null,
      shop: null,
    });
  }

  function padAttachment(
    partId: number,
    position: "front" | "rear",
    usageId: string,
  ) {
    return new Attachment({
      part_id: partId,
      attached: "2023-01-01T00:00:00Z",
      gear: 100,
      what: 21,
      position,
      detached: maxDate.getTime(),
      name: position,
      usage: usageId,
    });
  }

  // front pad: 97 km used of 100 (warn band); rear pad: 1 km (ok)
  function seedPads(secondBikeRearOnly = false) {
    parts.setMap([
      bikePart(),
      new Part(padData(7, "Front pad", "uf")),
      new Part(padData(8, "Rear pad", "ur")),
      ...(secondBikeRearOnly
        ? [
            new Part({
              id: 200,
              owner: 1,
              what: 1,
              name: "Bike 2",
              purchase: "2023-01-01T00:00:00Z",
              last_used: "2024-01-01T00:00:00Z",
              usage: "u200",
              disposed_at: null,
              shop: null,
            }),
            new Part(padData(9, "Rear pad 2", "u9")),
          ]
        : []),
    ]);
    usages.setMap([
      usage("uf", { distance: 97000 }),
      usage("ur", { distance: 1000 }),
      usage("ub", {}),
      ...(secondBikeRearOnly
        ? [usage("u200", {}), usage("u9", { distance: 1000 })]
        : []),
    ]);
    attachments.setMap([
      padAttachment(7, "front", "uf"),
      padAttachment(8, "rear", "ur"),
      ...(secondBikeRearOnly
        ? [
            new Attachment({
              part_id: 9,
              attached: "2023-01-01T00:00:00Z",
              gear: 200,
              what: 21,
              position: "rear",
              detached: maxDate.getTime(),
              name: "rear",
              usage: "u9",
            }),
          ]
        : []),
    ]);
  }

  const frontPlan = () =>
    new ServicePlan({
      id: "PF",
      part: null,
      what: 21,
      position: "front",
      name: "Front pads",
      km: 100,
    });
  const rearPlan = () =>
    new ServicePlan({
      id: "PR",
      part: null,
      what: 21,
      position: "rear",
      name: "Rear pads",
      km: 100,
    });
  const genericPlan = () =>
    new ServicePlan({
      id: "PG",
      part: null,
      what: 21,
      position: null,
      name: "Pads",
      km: 100,
    });
  const dedicatedFront = () =>
    new ServicePlan({
      id: "DF",
      part: 7,
      what: 21,
      name: "Front pad plan",
      km: 100,
    });
  const dedicatedRear = () =>
    new ServicePlan({
      id: "DR",
      part: 8,
      what: 21,
      name: "Rear pad plan",
      km: 100,
    });

  beforeEach(async () => {
    parts.setMap([]);
    attachments.setMap([]);
    plans.setMap([]);
    services.setMap([]);
    usages.setMap([]);
    await loadTypes([posBikeType, posWheelType, posPadType]);
  });

  it("resolves a front-position plan's row to the front pad", () => {
    seedPads();
    plans.setMap([frontPlan()]);
    const rows = plansForAssembly(bikePart()).filter((p) => p.id == "PF");
    expect(rows.map((p) => p.part)).toEqual([7]);
    expect(partForPlanGear(frontPlan(), 100)?.id).toBe(7);
  });

  it("resolves a rear-position plan's row to the rear pad", () => {
    seedPads();
    plans.setMap([rearPlan()]);
    const rows = plansForAssembly(bikePart()).filter((p) => p.id == "PR");
    expect(rows.map((p) => p.part)).toEqual([8]);
    expect(partForPlanGear(rearPlan(), 100)?.id).toBe(8);
  });

  it("counts the front pad's due-ness for the front plan's badge", () => {
    seedPads();
    plans.setMap([frontPlan()]);
    expect(alertCounts([frontPlan()])).toEqual({ warn: 1, alert: 0 });
  });

  it("gives a position-less plan one row per attached position", () => {
    seedPads();
    plans.setMap([genericPlan()]);
    const rows = plansForAssembly(bikePart()).filter((p) => p.id == "PG");
    expect(rows.map((p) => p.part)).toEqual([7, 8]);
  });

  it("counts each position's due-ness for a position-less plan's badge", () => {
    seedPads();
    plans.setMap([genericPlan()]);
    expect(alertCounts([genericPlan()])).toEqual({ warn: 1, alert: 0 });
  });

  it("never matches an attachment at a different position", () => {
    seedPads();
    plans.setMap([frontPlan()]);
    // plan list: no row for the rear pad
    const rows = plansForAssembly(bikePart()).filter((p) => p.id == "PF");
    expect(rows.map((p) => p.part)).toEqual([7]);
    // service-modal candidates: absent for the rear pad, present for the front
    expect(plansForPart(8).map((p) => p.id)).not.toContain("PF");
    expect(plansForPart(7).map((p) => p.id)).toContain("PF");
  });

  it("ignores other-position attachments in a positioned plan's coverage", () => {
    seedPads(true);
    // a dedicated plan for bike 200's rear pad: the rear attachment and its
    // plan must not affect the front plan's coverage
    plans.setMap([
      frontPlan(),
      new ServicePlan({
        id: "DR2",
        part: 9,
        what: 21,
        name: "Rear pad 2 plan",
        km: 100,
      }),
    ]);
    const gears = gearsForPlan(frontPlan())
      .map((p) => p.id!)
      .sort((a, b) => a - b);
    expect(gears).toEqual([100, 200]);
  });

  it("removes only the dedicated part's position from a position-less plan's coverage", () => {
    seedPads();
    plans.setMap([genericPlan(), dedicatedFront()]);
    // the bike stays in coverage: the rear pad is still uncovered
    expect(gearsForPlan(genericPlan()).map((p) => p.id)).toEqual([100]);
    // the plan list keeps the rear pad's row and the front under its plan
    const rows = plansForAssembly(bikePart()).filter((p) => p.id == "PG");
    expect(rows.map((p) => p.part)).toEqual([8]);
    // the badge counts the front pad under the dedicated plan and the
    // uncovered rear pad under the generic one
    expect(alertCounts(plansForAssembly(bikePart()))).toEqual({
      warn: 1,
      alert: 0,
    });
  });

  it("removes the gear once every position has a dedicated plan", () => {
    seedPads();
    plans.setMap([genericPlan(), dedicatedFront(), dedicatedRear()]);
    expect(gearsForPlan(genericPlan())).toEqual([]);
  });

  it("lists a position-less gear-level plan once on a positioned type", () => {
    seedPads();
    // a plan bound to the gear itself (no position) matches both attached
    // positions; the plan list carries it once, not once per position
    const gearPlan = new ServicePlan({
      id: "GP",
      part: 100,
      what: 21,
      name: "Bike pads",
      km: 100,
    });
    plans.setMap([gearPlan]);
    const rows = plansForAssembly(bikePart()).filter((p) => p.id == "GP");
    expect(rows.map((p) => p.part)).toEqual([100]);
  });
});

describe("planCmp", () => {
  it("orders by type, then position, then part, then id", () => {
    const P1 = plan({ id: "P1", part: 100, what: 1 });
    const P4 = plan({ id: "P4", part: null, what: 10, position: "rear" });
    const P3 = plan({ id: "P3", part: null, what: 10, position: "front" });
    // P3 (front) sorts before P4 (rear) within the same type even though
    // P4 is listed first.
    expect([P1, P4, P3].sort(planCmp).map((p) => p.id)).toEqual([
      "P1",
      "P3",
      "P4",
    ]);
  });

  it("sorts a position-less plan before the positioned ones", () => {
    const A = plan({ id: "A", part: null, what: 10, position: null });
    const B = plan({ id: "B", part: null, what: 10, position: "front" });
    expect([B, A].sort(planCmp).map((p) => p.id)).toEqual(["A", "B"]);
  });

  it("orders by type, then part, then id", () => {
    const P1 = plan({ id: "P1", part: 5, what: 20 });
    const P2 = plan({ id: "P2", part: 5, what: 10 });
    const P3 = plan({ id: "P3", part: 5, what: 10 });
    expect([P1, P2, P3].sort(planCmp).map((p) => p.id)).toEqual([
      "P2",
      "P3",
      "P1",
    ]);
  });

  it("orders by position, then part within a type", () => {
    const B = plan({ id: "B", part: 7, what: 10, position: "front" });
    const C = plan({ id: "C", part: 100, what: 10, position: "front" });
    const D = plan({ id: "D", part: 7, what: 10, position: "rear" });
    expect([C, D, B].sort(planCmp).map((p) => p.id)).toEqual(["B", "C", "D"]);
  });
});

describe("isTemplate", () => {
  beforeEach(() => {
    plans.setMap([]);
  });

  it("is false for a plan bound to a specific part", () => {
    const p = plan({ id: "P1", part: 5 });
    plans.setMap([p]);
    expect(isTemplate(p)).toBe(false);
  });

  it("is true when the plan is absent from the map", () => {
    const p = plan({ id: "P1", part: 5 });
    expect(isTemplate(p)).toBe(true);
  });

  it("is true for a plan without a part", () => {
    const p = plan({ id: "P1", part: null });
    plans.setMap([p]);
    expect(isTemplate(p)).toBe(true);
  });
});

describe("localizeLimitKey", () => {
  it("returns the localized label for a known key", () => {
    expect(localizeLimitKey("kJ")).toBe("energy");
  });

  it("falls back to the key for an unknown key", () => {
    expect(localizeLimitKey("bogus" as limit_keys)).toBe("bogus");
  });
});
