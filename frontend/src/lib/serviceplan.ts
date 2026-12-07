import {
  att_at,
  atts_at,
  attachment_for_part,
  part_at,
  type Attachment,
} from "./attachment";
import { by, mapableState, stateValues } from "./mapable.svelte";
import { Part, parts } from "./part";
import { Service, services } from "./service";
import { handleError, myfetch } from "./utils";
import { Type, types, type Position } from "./types.svelte";
import { displayMetrics } from "./usage";
import { m } from "../../paraglide/messages";

export type limit_keys =
  "days" | "hours" | "km" | "climb" | "descend" | "rides" | "kJ";

const is_set = (n: number | null) => n != null && n > 0;

/** The wire shape of a plan's limits (the /api/plan JSON): each limit is an
 * integer or absent, arriving as a number from the stream and a string from
 * the form. */
interface LimitsData {
  days?: number | string | null;
  hours?: number | string | null;
  km?: number | string | null;
  climb?: number | string | null;
  descend?: number | string | null;
  rides?: number | string | null;
  kJ?: number | string | null;
}

/** The wire shape of a full plan (the /api/plan JSON). */
interface PlanData extends LimitsData {
  id?: string;
  part?: number | null;
  what?: number | null;
  position?: Position | null;
  name?: string;
  snoozes?: Record<number, number>;
}

/** Coerce a wire limit value to a number: `parseInt` of the string form, so a
 * number, a numeric string, or an absent value all yield the same result. */
function to_limit(v: number | string | null | undefined): number | null {
  return parseInt(String(v ?? "")) || null;
}

export class Limits {
  /// Time until service
  days: number | null;
  /// Usage time
  hours: number | null;
  /// Usage distance
  km: number | null;
  /// Overall climbing
  climb: number | null;
  /// Overall descending
  descend: number | null;
  /// number of activities
  rides: number | null;
  /// energy in kilJoule
  kJ: number | null;

  constructor(data: LimitsData) {
    this.days = to_limit(data.days);
    this.hours = to_limit(data.hours);
    this.km = to_limit(data.km);
    this.climb = to_limit(data.climb);
    this.descend = to_limit(data.descend);
    this.rides = to_limit(data.rides);
    this.kJ = to_limit(data.kJ);
  }

  static keys: limit_keys[] = [
    "days",
    "rides",
    "hours",
    "km",
    "climb",
    "descend",
    "kJ",
  ];

  static valid(l: Limits) {
    return (
      is_set(l.days) ||
      is_set(l.hours) ||
      is_set(l.km) ||
      is_set(l.climb) ||
      is_set(l.descend) ||
      is_set(l.rides) ||
      is_set(l.kJ)
    );
  }

  to_object() {
    return { ...this };
  }

  set_from_object(a: LimitsData) {
    Object.assign(this, a);
  }
}

export class ServicePlan extends Limits {
  id?: string;
  /// the gear or part involved
  /// if part is None the plan is a generic plan for its type
  /// if it's set the plan is specific to that part
  part: number | null;
  /// This is only really used for generic plans
  /// for a specific part it is set to the PartType of the part
  what: number;
  /// The slot this plan targets: a plan with a position targets only that
  /// slot of the part type; a plan with no position covers the whole type.
  position: Position | null;
  name: string;
  /// The accumulated snooze fraction per part: snoozing a (part, plan)
  /// extends the plan's effective limits for that part by this fraction.
  /// The plan owns the state; any edit of the plan resets it to empty.
  snoozes: Record<number, number>;
  constructor(data: PlanData) {
    super(data);
    this.id = data.id || "00000000-0000-0000-0000-000000000000";
    this.part = data.part ?? null;
    this.what = data.what ?? 0;
    this.position = data.position || null;

    this.name = data.name || "";
    this.snoozes = data.snoozes || {};
  }

  /// The writes answer 204 (201 for creates): the change rides the stream
  /// frame, so the handlers only await the write.
  async create() {
    return await myfetch("/api/plan", "POST", this).catch(handleError);
  }

  async update() {
    return await myfetch("/api/plan", "PUT", this).catch(handleError);
  }

  async delete() {
    await myfetch("/api/plan/" + this.id, "DELETE").catch(handleError);
  }

  /// Snooze this plan for a part by a fraction: the fraction stacks onto the
  /// part's accumulated snooze. The write answers 204; the updated plan rides
  /// the stream frame.
  async snooze(part: number, fraction: number) {
    return await myfetch("/api/plan/" + this.id + "/snooze", "POST", {
      part,
      fraction,
    }).catch(handleError);
  }

  valid() {
    return Limits.valid(this) && this.name.length > 0 && this.what > 0;
  }

  services(part: Part | null): Service[] {
    return stateValues(services)
      .filter((s) => s.part_id == part?.id && s.plans.includes(this.id!))
      .sort(by("time"));
  }

  /// The part's accumulated snooze fraction for this plan: 0 when the part is
  /// not snoozed on it. It extends the plan's effective limits for that part
  /// by this fraction, so a snoozed (part, plan) shows the remaining limits
  /// stretched by `base × (1 + f)`.
  snooze_fraction(part: Part | null): number {
    return part?.id != null ? (this.snoozes[part.id] ?? 0) : 0;
  }
}

/** Sort order for plan lists: type, then slot (a slot-less plan first),
 * then part, then id; nulls sort first via a -1 sentinel; ids compare as
 * strings.
 */
export function planCmp(a: ServicePlan, b: ServicePlan): number {
  if (a.what != b.what) return a.what < b.what ? -1 : 1;
  const slotRank = (p: Position | null) =>
    p == null ? -1 : p == "front" ? 0 : 1;
  let as = slotRank(a.position);
  let bs = slotRank(b.position);
  if (as != bs) return as < bs ? -1 : 1;
  let ap = a.part ?? -1;
  let bp = b.part ?? -1;
  if (ap != bp) return ap < bp ? -1 : 1;
  return a.id! < b.id! ? -1 : a.id! > b.id! ? 1 : 0;
}

/** The row identity of a plan: its id plus the part it resolved to. A
 * position-less plan on a positioned type clones into one row per attached
 * position, and the clones share the plan's id, so the part disambiguates
 * the rows.
 */
export function planKey(plan: ServicePlan): string {
  return plan.id! + ":" + (plan.part ?? "");
}

/** The plan's effective limit for a key on a part: the base limit extended by
 * the part's accumulated snooze fraction, `base × (1 + f)`. A snoozed
 * (part, plan) shows its remaining limits stretched by this factor.
 */
function effective_limit(
  plan: ServicePlan,
  key: limit_keys,
  part: Part | null,
): number {
  return (plan[key] as number) * (1 + plan.snooze_fraction(part));
}

/** Remaining limits after the part's usage since its latest service.
 * A limit of zero or unset means the key is inactive; hours and km floor
 * the metrics door's display-unit output — equal to flooring the raw
 * seconds/meters, because the usage read here is a wire usage (the
 * backend's Usage carries no duration field) or a delta of those, whose
 * duration stays falsy, so the door's time→duration fallback can never
 * fire; the usage delta is taken from the latest service. A snoozed part's
 * limits are extended by its accumulated snooze fraction.
 */
function due_for(
  plan: ServicePlan,
  part: Part | null,
  service: Service | undefined,
): Limits {
  let res = new Limits({});
  if (part == null || part.what != plan.what) return res;
  let { usage, days } = Service.period(service, part, null);
  let metrics = displayMetrics(usage);
  if (plan.days) res.days = effective_limit(plan, "days", part) - days;
  if (plan.hours)
    res.hours =
      effective_limit(plan, "hours", part) - Math.floor(metrics.hours);
  if (plan.km)
    res.km = effective_limit(plan, "km", part) - Math.floor(metrics.km);
  if (plan.climb)
    res.climb = effective_limit(plan, "climb", part) - usage.climb;
  if (plan.descend)
    res.descend = effective_limit(plan, "descend", part) - usage.descend;
  if (plan.rides)
    res.rides = effective_limit(plan, "rides", part) - usage.count;
  if (plan.kJ) res.kJ = effective_limit(plan, "kJ", part) - usage.energy;
  return res;
}

/** Per-limit severity verdict. */
type severity = "ok" | "warn" | "alert";

/**
 * Per-limit severity: "alert" when the remaining is negative, "warn"
 * when it is within 5% of the limit, else "ok". The badge and chip
 * render from this verdict; the cross-limit scan folds it below.
 */
function severity_for(due: number, plan: number): severity {
  if (due < 0) return "alert";
  if (due < plan * 0.05) return "warn";
  return "ok";
}

/** Severity of a plan for its part: "alert" when any due value is
 * negative, "warn" when any due value is within 5% of its limit, else
 * "" (ok, or no active limit). The scan runs in the fixed key order,
 * skipping zero-remaining limits, with overdue beating the band. The
 * plan row gates its snooze action on this verdict.
 */
export function alertForPlan(
  plan: ServicePlan,
  part: Part,
  service: Service | undefined,
): severity | "" {
  let res: severity | "" = "";
  let due = due_for(plan, part, service);
  for (const key of ServicePlan.keys) {
    if (!due[key]) continue;
    let s = severity_for(due[key]!, effective_limit(plan, key, part));
    if (s == "alert") res = "alert";
    else if (s == "warn" && res == "") res = "warn";
  }
  return res;
}

/** find plans for this part only: the plans bound to the part itself (its
 * own type), not the gear-level plans for a slot of a subtype on it */
function plans_for_this_part(part_id: number | undefined) {
  const part = part_id != null ? parts[part_id] : undefined;
  return stateValues(plans).filter(
    (p) => p.part == part_id && (part == null || p.what == part.what),
  );
}

/** return plans for this part.
 *
 * If there is a specific plan for this part, the generic plans do not apply
 */
function plans_for_attachee(att: Attachment) {
  // a plan matches this attachment iff its position is absent or the
  // attachment's position: a position-less plan covers the whole type
  let matches = (p: ServicePlan) =>
    p.position == null || p.position == att.position;
  // find plans for this part and gear-level plan for the slot
  let res = stateValues(plans).filter(
    (p) =>
      (p.part == att.part_id || (p.part == att.gear && p.what == att.what)) &&
      matches(p),
  );
  if (res.length != 0) return res;

  // find generic plans for this type
  return stateValues(plans)
    .filter((p) => p.part == null && p.what == att.what && matches(p))
    .map((p) => new ServicePlan({ ...p, part: att.part_id }));
}

function plans_at_slot(part: Part, type: Type, slot: Position) {
  // the attachment at this slot, if any
  let att = att_at(part.id!, type.id, slot);
  if (att) {
    return plans_for_attachee(att);
  }

  // the slot is empty: the gear-level plan for this slot, else the generic
  // plan for this slot mapped onto the gear (the install-part row)
  let res = stateValues(plans).filter(
    (p) =>
      p.part == part.id &&
      p.what == type.id &&
      (p.position == null || p.position == slot),
  );
  if (res.length > 0) return res;

  return stateValues(plans)
    .filter(
      (p) =>
        p.part == null &&
        p.what == type.id &&
        (p.position == null || p.position == slot),
    )
    .map((p) => new ServicePlan({ ...p, part: part.id }));
}

function plans_for_subtype(part: Part, type: Type) {
  const slots: Position[] =
    type.positions.length > 0 ? type.positions : ["single"];
  let res: ServicePlan[] = [];
  let seen = new Set<string>();
  for (const slot of slots) {
    // a plan matching several slots (a position-less plan on a positioned
    // type) is listed once per resolved part; an uncloned plan (a
    // gear-level one) is listed once
    for (const p of plans_at_slot(part, type, slot)) {
      let key = planKey(p);
      if (seen.has(key)) continue;
      seen.add(key);
      res.push(p);
    }
  }
  return res;
}

export function localizeLimitKey(key: limit_keys): string {
  // SAFETY: the paraglide module exposes one function per compiled message
  // key; an unknown key is checked below and falls back to the raw key.
  const fn = (m as unknown as Record<string, () => string>)[`limit_${key}`];
  return typeof fn === "function" ? fn() : key;
}

/*
 * Doors: the narrow public surface of the plan rule.
 * Signatures carry only entity values and time; the rule reads the module's
 * state objects in the function bodies. Dependencies register at the
 * enclosing reactive call site.
 */

/**
 * The plan module's per-limit due value: the remaining `due`, the limit
 * `plan`, and the severity verdict the module computes for it (see
 * severity_for). The badge and chip render from it; the part-card status
 * module will expose the same value. A one-export extension of the plan
 * rule's public surface.
 */
export class Due {
  due: number;
  plan: number;
  severity: severity;
  constructor(due: number, plan: number, severity: severity) {
    this.due = due;
    this.plan = plan;
    this.severity = severity;
  }
}

/**
 * The physical parts a plan targets at its slot on a gear: the part at the
 * plan's position for a positioned plan, each part at an attached position
 * for a position-less plan on a positioned type, the part at the slot for
 * every other plan, and the gear itself when nothing is attached at the
 * slot (the install-part row).
 */
export function partsForPlanGear(plan: ServicePlan, gear?: number): Part[] {
  let base = gear ?? plan.part;
  if (!base) return [];
  let positions =
    plan.position != null
      ? [plan.position]
      : (types?.[plan.what]?.positions ?? []);
  if (positions.length == 0) {
    let p = parts[part_at(base, plan.what, plan.position)];
    return p ? [p] : [];
  }
  let res: Part[] = [];
  for (const pos of positions) {
    let att = att_at(base, plan.what, pos);
    if (!att) continue;
    let p = parts[att.part_id];
    if (p != null && !res.some((x) => x.id == p.id)) res.push(p);
  }
  // nothing attached at the plan's position: the gear itself
  if (res.length == 0) {
    let p = parts[base];
    if (p) res.push(p);
  }
  return res;
}

/**
 * Resolve the physical part for a plan's gear: the part attached at the
 * plan's slot on the gear, at the plan's position, falling back to the
 * gear part itself.
 */
export function partForPlanGear(plan: ServicePlan, gear?: number): Part | null {
  return partsForPlanGear(plan, gear)[0] ?? null;
}

/**
 * A gear-level plan targets a subtype slot of its part: the plan is bound
 * to the part and its type differs from the part's own type (a
 * part-specific plan names the part's own type). A plan with no part, or
 * with no type yet (a draft), is not gear-level.
 */
export function isGearLevel(plan: ServicePlan, part?: Part | null): boolean {
  return (
    plan.part != null &&
    part != null &&
    plan.part == part.id &&
    plan.what != 0 &&
    plan.what != part.what
  );
}

/**
 * The physical parts a service plan is associated with: its specific part,
 * or the active, uncovered parts of the type for a generic plan.
 */
export function gearsForPlan(plan: ServicePlan): Part[] {
  if (plan.part) return [parts[plan.part]];

  let main = types[plan.what].main;
  let all = stateValues(plans);
  // a plan covers a gear's slot when it is a gear-level plan for that gear
  // (the plan's type a subtype of the gear's type — the gear's own type is
  // a part-specific plan) and its position is absent or the slot's
  const gearLevel = (r: ServicePlan, p: Part, slot: Position | null) =>
    isGearLevel(r, p) &&
    r.what == plan.what &&
    (r.position == null || r.position == slot);
  return stateValues(parts).filter((p) => {
    if (p.disposed_at != null || main != p.what) return false;
    // the gear's live attachments of the plan's type at the slot,
    // restricted to the plan's position for a positioned plan
    let atts = atts_at(p.id!, plan.what, plan.position);
    // a gear with no targeted attachment is in coverage unless a
    // gear-level plan of the same slot covers it
    if (atts.length == 0) {
      return !all.some((r) => gearLevel(r, p, plan.position));
    }
    // a gear stays in coverage while any of its targeted attachments is
    // not covered by a dedicated plan
    return atts.some(
      (att) =>
        !all.some(
          (r) =>
            gearLevel(r, p, att.position) ||
            (r.part == att.part_id &&
              (r.position == null || r.position == att.position)),
        ),
    );
  });
}

/**
 * Band counts over the plans' parts: how many sit in the warn band and
 * how many are overdue.
 */
export function alertCounts(plans: ServicePlan[]): {
  warn: number;
  alert: number;
} {
  let res = { warn: 0, alert: 0 };
  plans.forEach((plan) => {
    gearsForPlan(plan).forEach((gear) => {
      partsForPlanGear(plan, gear.id).forEach((part) => {
        let serviceList = plan.services(part);
        let alert = alertForPlan(plan, part, serviceList.at(0));
        if (alert == "warn") res.warn++;
        else if (alert == "alert") res.alert++;
      });
    });
  });
  return res;
}

/**
 * Plans for a part at a pinned time or now, in record order (unsorted);
 * the caller sorts with planCmp.
 */
export function plansForPart(
  part: number | undefined,
  time: Date = new Date(),
): ServicePlan[] {
  let att = attachment_for_part(part, time);
  return att ? plans_for_attachee(att) : plans_for_this_part(part);
}

/**
 * Plans for a part and the parts it assembles through its type's subtypes,
 * in walk order (unsorted); the caller sorts with planCmp.
 */
export function plansForAssembly(part: Part): ServicePlan[] {
  return types[part.what]
    .subtypes()
    .reduce(
      (list, type) => list.concat(plans_for_subtype(part, type)),
      plansForPart(part.id),
    );
}

/**
 * Whether a plan is a template (not bound to a specific part): true for a
 * generic plan, or when the plan is not (or no longer) in the map.
 */
export function isTemplate(plan: ServicePlan): boolean {
  return typeof (plan.id && plans[plan.id]?.part) !== "number";
}

/**
 * Nearest remaining limit per key across the part's plan list, as the
 * module's per-limit NextDue value (remaining, limit, severity verdict).
 */
export function duesForPlans(
  part: Part | null,
  plans: ServicePlan[],
): Partial<Record<limit_keys, Due>> {
  const result: Partial<Record<limit_keys, Due>> = {};
  for (const plan of plans) {
    const serviceList = plan.services(part);
    const due = due_for(plan, part, serviceList.at(0));
    for (const key of Limits.keys) {
      const p = (plan[key] as number | null) ?? null;
      const d = due[key] as number | null;
      if (p == null || d == null) continue;
      const eff = effective_limit(plan, key, part);
      if (result[key] == null || d < result[key]!.due) {
        result[key] = new Due(d, eff, severity_for(d, eff));
      }
    }
  }
  return result;
}

export const plans = mapableState("id", (s) => new ServicePlan(s));
