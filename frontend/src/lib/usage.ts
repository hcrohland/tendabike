import { Activity } from "./activity";
import { mapableState } from "./mapable.svelte";

export class Usage {
  id: string;
  count: number;
  climb: number;
  descend: number;
  distance: number;
  time: number;
  duration: number;
  energy: number;

  constructor(data?: any) {
    if (data) {
      this.id = data.id;
      this.count = data.count;
      this.climb = data.climb;
      this.descend = data.descend;
      this.distance = data.distance;
      this.time = data.time;
      this.duration = data.duration;
      this.energy = data.energy;
    } else {
      this.id = "";
      this.count = 0;
      this.climb = 0;
      this.descend = 0;
      this.distance = 0;
      this.time = 0;
      this.duration = 0;
      this.energy = 0;
    }
  }

  /// Accumulates an activity or usage, applying the reading rules
  /// (descend→climb, time⇄duration, missing→0) at accumulation time, in
  /// storage units. `displayMetrics` is the display-side pair: the same
  /// rules in display units. The two stay separate on purpose —
  /// accumulating through the door would round-trip the integers through
  /// float conversions and risk precision (the reason spec #1129 rejected
  /// the coercing door).
  add(a: Usage | Activity) {
    this.count += a.count || 1;
    this.climb += a.climb || 0;
    this.descend += a.descend || a.climb || 0;
    this.distance += a.distance || 0;
    this.time += a.time || a.duration || 0;
    this.duration += a.duration || a.time || 0;
    this.energy += a.energy || 0;
  }

  sub(rhs = new Usage()) {
    return new Usage({
      id: this.id,
      count: this.count - rhs.count,
      climb: this.climb - rhs.climb,
      descend: this.descend - rhs.descend,
      distance: this.distance - rhs.distance,
      time: this.time - rhs.time,
      duration: this.duration - rhs.duration,
      energy: this.energy - rhs.energy,
    });
  }
}

export const usages = mapableState("id", (u) => new Usage(u));

/** The six display metrics an activity or usage reads as: rides, hours, km,
 * climb, descend, and energy — in display units, fallback-applied. */
export interface Metrics {
  rides: number;
  hours: number;
  km: number;
  climb: number;
  descend: number;
  energy: number;
}

/**
 * The metrics door: how an activity or a usage is read as metrics, in one
 * place. It applies the reading rules — descend falls back to climb, time
 * falls back to duration, a missing value reads as 0, and an activity counts
 * as one ride — and the unit conversions (s→h, m→km). Pure: no state read,
 * no side effects. The activity card renders from it and the plan rule
 * floors its hours/km, so display and due-ness cannot diverge on a rule or
 * a unit. Accumulated-Usage surfaces — the usage chips, TotalsCard, the
 * statistics — are exempt: their values already carry the rules, applied at
 * accumulation (the backend's `Activity::usage` for wire usages, `add()` for
 * frontend totals), so re-applying them would rewrite a stored value (a
 * recorded zero descend reads as its climb) and they read stored values
 * as-is.
 */
export function displayMetrics(a: Activity | Usage): Metrics {
  const climb = a.climb || 0;
  return {
    rides: a instanceof Activity ? 1 : a.count,
    hours: (a.time || a.duration || 0) / 3600,
    km: (a.distance || 0) / 1000,
    climb,
    descend: a.descend || climb,
    energy: a.energy || 0,
  };
}
