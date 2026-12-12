// The metric chips the activity cards and the value-import preview share:
// one label map and one formatter, so the preview reads like the rest of the
// app (spec #1164, US 18) and the two cannot drift.

import { fmtNumber, fmtSeconds } from "./utils";
import type { ValueField } from "./csvimport";

/// The metric fields a chip shows — the activity's updatable values; the
/// value import commits onto these same fields (csvimport's `ValueField`,
/// the single source of the set).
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
