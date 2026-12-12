import { Activity } from "./activity";
import { mapableState } from "./mapable.svelte";
import { fmtNumber, fmtSeconds } from "./utils";
import type { ValueField } from "./csvimport";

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

// The metric chips the activity cards and the value-import preview share:
// the metric fields are the Usage entity's values, so the concept lives
// here — one label map and one formatter, so the preview reads like the
// rest of the app (spec #1164, US 18) and the two cannot drift.

/// The metric fields a chip shows — the usage values; the value import
/// commits onto these same fields (csvimport's `ValueField`, the single
/// source of the set).
export type MetricField = ValueField;

/// The chip unit labels, the one source both the activity cards and the
/// value-import preview read.
export const METRIC_LABEL: Record<MetricField, string> = {
  climb: "↑m",
  descend: "↓m",
  distance: "km",
  time: "h",
  duration: "h",
  energy: "kJ",
};

/// Format one metric value the way the chips show it: distance in km
/// (metres ÷ 1000, rounded), time-like fields via fmtSeconds, the rest via
/// fmtNumber.
export function fmtMetric(field: MetricField, n: number): string {
  if (field === "distance") return fmtNumber(Math.round(n / 1000));
  if (field === "time" || field === "duration") return fmtSeconds(n);
  return fmtNumber(n);
}
