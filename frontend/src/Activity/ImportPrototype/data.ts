// PROTOTYPE — throwaway code answering "what should the CSV import
// preview look like?". Not production: fake data, hand-rolled CSV split,
// no commit (stubs). Fold the winning variant's decisions into the real
// code, then move this folder onto the throwaway branch.

/// The activity fields a CSV column can be mapped onto — the import is
/// not limited to climb/descend; every updatable numeric field is a target.
export const FIELDS = [
  "start",
  "title",
  "climb",
  "descend",
  "distance",
  "time",
  "duration",
  "energy",
] as const;
export type Field = (typeof FIELDS)[number];

export const FIELD_LABELS: Record<Field, string> = {
  start: "Start time",
  title: "Title",
  climb: "Climb (m)",
  descend: "Descend (m)",
  distance: "Distance (km)",
  time: "Time",
  duration: "Duration",
  energy: "Energy (kcal)",
};

/// Column aliases — today's backend aliases plus the new value columns.
const ALIASES: Record<Field, string[]> = {
  start: ["Datum", "Date"],
  title: ["Titel", "Title"],
  climb: ["climb"],
  descend: [
    "descend",
    "Negativer Höhenunterschied",
    "Abstieg gesamt",
    "Total Descent",
  ],
  distance: ["Distanz", "Distance"],
  time: ["Zeit", "Time"],
  duration: ["Dauer", "Duration"],
  energy: ["Kalorien", "Energy", "Calories"],
};

/// Auto-detect the field a column header stands for (first alias wins).
export function autoMap(header: string): Field | undefined {
  return FIELDS.find((f) => ALIASES[f].includes(header));
}

// --- fake fixtures -------------------------------------------------------

/// A fake activity: `localMinute` is the stored start expressed in the
/// stored (30-min-rounded) offset, floored to the minute — the exact value
/// the server's minute-match rule compares against.
export interface FakeActivity {
  id: string;
  name: string;
  localMinute: string;
  climb?: number;
  descend?: number;
  distance?: number;
}

export const FAKE_ACTIVITIES: FakeActivity[] = [
  {
    id: "a1",
    name: "Morning Ride",
    localMinute: "2026-12-01 08:30",
    climb: 200,
    descend: 190,
  },
  { id: "a2", name: "Lunch Loop", localMinute: "2026-12-03 12:00", climb: 100 },
  {
    id: "a3",
    name: "Evening Spin",
    localMinute: "2026-12-05 18:45",
    distance: 29,
  },
  { id: "a4", name: "Twin A", localMinute: "2026-12-06 09:15" },
  { id: "a5", name: "Twin B", localMinute: "2026-12-06 09:15" },
  {
    id: "a6",
    name: "Weekend Century",
    localMinute: "2026-11-28 07:00",
    distance: 100,
  },
  // A wider pool so the per-row Activity select's nearest-6 cap is visible:
  // the real list runs into the thousands, but only the nearest few render.
  { id: "a7", name: "Recovery Spin", localMinute: "2026-12-02 10:00" },
  { id: "a8", name: "Hill Repeats", localMinute: "2026-12-04 14:00" },
  { id: "a9", name: "Commute", localMinute: "2026-12-07 09:00" },
  { id: "a10", name: "Sunday Loop", localMinute: "2026-12-08 16:00" },
];

/// A Garmin-style export exercising every row outcome: matched, duplicated
/// (two rows on one activity), ambiguous (two activities at one minute),
/// unmatched — plus German thousands separators and an English alias.
/// "Höhenmeter bergauf" is a climb synonym the aliases do NOT know — the
/// demo column for the "add another column" control.
export const SAMPLE_CSV = `Datum,Title,Negativer Höhenunterschied,climb,Höhenmeter bergauf,Distanz,Dauer,Kalorien
2026-12-01 08:30:00,Morning Ride,240,250,255,25.400,3600,850
2026-12-03 12:00:00,Lunch Loop,120,110,115,12.100,1800,420
2026-12-05 18:45:00,Evening Spin,300,310,315,30.000,5400,1200
2026-12-05 18:45:00,Evening Spin (again),305,312,318,30.100,5400,1210
2026-12-06 09:15:00,Twinstar,80,75,78,8.000,900,200
2026-12-09 10:00:00,Ghost Ride,50,40,42,5.000,600,100`;

// --- parsing (prototype-grade: no quoting support, fixtures have none) ---

export interface ParsedCsv {
  headers: string[];
  rows: string[][];
}

export function parseCsv(text: string): ParsedCsv {
  const lines = text.split(/\r?\n/).filter((l) => l.trim() !== "");
  const headers = lines[0].split(",");
  return { headers, rows: lines.slice(1).map((l) => l.split(",")) };
}

/// The backend number rule, verbatim: strip all `.` (German thousands
/// separators), parse as integer.
export function parseNumber(s: string): number | undefined {
  const n = parseInt(s.replaceAll(".", ""));
  return Number.isNaN(n) ? undefined : n;
}

// --- matching -------------------------------------------------------------

export type RowStatus = "matched" | "unmatched" | "ambiguous" | "duplicate";

export interface ImportRow {
  index: number;
  cells: string[];
  /// The minute the row's start column names — the match key.
  minute: string;
  title: string;
  status: RowStatus;
  /// The activities whose local minute equals the row's (0, 1, or 2+).
  candidates: FakeActivity[];
}

/// The minute-match rule, duplicated faithfully: an activity matches when
/// its stored start in its stored offset, floored to the minute, equals the
/// CSV wall clock floored to the minute. The server adds Ambiguous on 2+
/// and NotFound on 0; the preview turns both into user-resolvable states.
export function matchRows(
  parsed: ParsedCsv,
  mapping: Record<string, Field | undefined>,
): ImportRow[] {
  const startCol = parsed.headers.findIndex((h) => mapping[h] === "start");
  const titleCol = parsed.headers.findIndex((h) => mapping[h] === "title");
  const seen = new Map<string, number>(); // activity id -> first row index
  const rows: ImportRow[] = parsed.rows.map((cells, index) => {
    const minute = startCol >= 0 ? cells[startCol].slice(0, 16) : "";
    const candidates = FAKE_ACTIVITIES.filter((a) => a.localMinute === minute);
    let status: RowStatus;
    if (candidates.length === 0) status = "unmatched";
    else if (candidates.length > 1) status = "ambiguous";
    else if (seen.has(candidates[0].id)) status = "duplicate";
    else status = "matched";
    if (candidates.length === 1 && !seen.has(candidates[0].id)) {
      seen.set(candidates[0].id, index);
    }
    return {
      index,
      cells,
      minute,
      title: titleCol >= 0 ? cells[titleCol] : `Row ${index + 1}`,
      status,
      candidates,
    };
  });
  return rows;
}

/// The default mapping: auto-detect every column.
export function defaultMapping(
  headers: string[],
): Record<string, Field | undefined> {
  return Object.fromEntries(headers.map((h) => [h, autoMap(h)]));
}

/// "YYYY-MM-DD HH:MM" (or with seconds) parsed to a local-clock instant.
/// Both sides of every comparison are wall clocks on one clock, so the
/// prototype never crosses timezones.
function minuteTime(minute: string): number {
  const [date, time] = minute.split(/[ T]/);
  const [y, m, d] = date.split("-").map(Number);
  const [hh, mm] = (time ?? "00:00").split(":").map(Number);
  return new Date(y, m - 1, d, hh, mm).getTime();
}

/// The activities nearest to the row's minute, closest first — the
/// suggestion pool for the matched-activity select. Ties break on the
/// stored minute so the order is stable.
export function nearest(minute: string, n: number): FakeActivity[] {
  if (!minute) return [];
  const t = minuteTime(minute.slice(0, 16));
  return FAKE_ACTIVITIES.map((a) => ({
    a,
    diff: Math.abs(minuteTime(a.localMinute) - t),
  }))
    .sort(
      (x, y) =>
        x.diff - y.diff || x.a.localMinute.localeCompare(x.a.localMinute),
    )
    .slice(0, n)
    .map((x) => x.a);
}
