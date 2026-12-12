// The client-side computation of the value import: a rider's CSV export is
// parsed, its columns mapped onto activity fields, and its rows matched to
// the rider's activities — all in the browser, as free functions over plain
// values, so the rules are testable without a UI (spec #1164). The commit
// composes the matched activities as full objects for the unified update
// lane (`Activity::update_many` behind `PUT /api/activ`); everything here is
// a preview, never entity state — the client-derivative principle of
// ADR-0002.

import Papa from "papaparse";

/// The fields a CSV column can be mapped onto. `start` and `title` are the
/// identity/match fields — they drive matching and the preview label, they
/// are never committed; the value fields are committed onto the matched
/// activity.
export const IDENTITY_FIELDS = ["start", "title"] as const;
export const VALUE_FIELDS = [
  "climb",
  "descend",
  "distance",
  "time",
  "duration",
  "energy",
] as const;
export type IdentityField = (typeof IDENTITY_FIELDS)[number];
export type ValueField = (typeof VALUE_FIELDS)[number];
export type ImportField = IdentityField | ValueField;
export const FIELDS: ImportField[] = [...IDENTITY_FIELDS, ...VALUE_FIELDS];

/// The column aliases, German and English: the existing backend table
/// (start/title/descend/climb) generalised to every value field.
const ALIASES: Record<ImportField, string[]> = {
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

/// A parsed CSV: the header row and the data rows, cells as raw strings.
export interface ParsedCsv {
  headers: string[];
  rows: string[][];
}

/// Parse the export with papaparse (RFC-4180 quoting); the first row is the
/// header, empty lines are skipped. A header-only export parses to zero
/// rows — a clear state, not an error.
export function parseCsv(text: string): ParsedCsv {
  const result = Papa.parse<string[]>(text, { skipEmptyLines: "greedy" });
  const [headers = [], ...rows] = result.data;
  return { headers, rows };
}

/// The backend's number rule, verbatim: strip the dot thousands separators,
/// parse as integer. A cell that is not a number parses to `undefined` —
/// flagged, never a crash.
export function parseNumber(raw: string): number | undefined {
  const n = parseInt(raw.replaceAll(".", ""));
  return Number.isNaN(n) ? undefined : n;
}

/// Auto-detect the field a column header stands for (first alias wins).
export function autoMap(header: string): ImportField | undefined {
  return FIELDS.find((f) => ALIASES[f].includes(header));
}

/// The default mapping: every column auto-detected against the aliases.
export function defaultMapping(
  headers: string[],
): Record<string, ImportField | undefined> {
  return Object.fromEntries(headers.map((h) => [h, autoMap(h)]));
}

/// An activity as the matcher sees it: the identity and the label, plus the
/// stored start with its retained UTC offset — the offset is what makes the
/// minute-match rule faithful across timezones and DST.
export interface Matchable {
  id: string;
  name: string;
  start: Date;
  /// The stored UTC offset in seconds east of UTC.
  utc_offset: number;
}

/// The minute-match rule: an activity's stored start, expressed in its
/// stored offset and floored to the minute, is its match key —
/// `"YYYY-MM-DD HH:MM"` on the wall clock the activity was recorded in.
/// This is the rule the import matches rows against; the commit carries the
/// resolved match and the domain applies it without re-deriving it.
export function localMinute(a: Matchable): string {
  const local = new Date(a.start.getTime() + a.utc_offset * 1000);
  const p = (n: number) => String(n).padStart(2, "0");
  return (
    `${local.getUTCFullYear()}-${p(local.getUTCMonth() + 1)}-` +
    `${p(local.getUTCDate())} ${p(local.getUTCHours())}:${p(
      local.getUTCMinutes(),
    )}`
  );
}

/// The CSV start is a wall-clock string parsed as-is (no offset): floor it
/// to the minute — the row's match key. A cell that is not a start parses
/// to `""`, which matches nothing: an unmatched, resolvable row.
function csvMinute(raw: string): string {
  const m = /^(\d{4}-\d{2}-\d{2})[ T](\d{2}:\d{2})/.exec(raw.trim());
  return m ? `${m[1]} ${m[2]}` : "";
}

/// The stored activity the commit composes from: the matcher's view plus
/// the fields the wire carries. The client's `Activity` instances satisfy
/// it structurally, so the commit builder stays a pure function over plain
/// values.
export interface StoredActivity extends Matchable {
  user_id: number;
  what: number;
  gear?: number;
  duration?: number;
  time?: number;
  climb?: number;
  descend?: number;
  distance?: number;
  energy?: number;
  device_name?: string;
}

/// The commit payload of the value import: the N matched activities as
/// full objects for the vec lane (`PUT /api/activ`), each composed from the
/// client's state — the stored activity with the mapped CSV values written
/// in. Unmapped fields and unparseable cells keep their stored values (the
/// client-side merge replaces the old "omitted field = unchanged"
/// semantics). `start` is composed from the stored activity — the spread
/// never writes the identity fields — so the client enforces its
/// immutability: the CSV start only drives the match.
export function commitActivities(
  rows: ImportRow[],
  picks: Record<number, string>,
  parsed: ParsedCsv,
  sourceOf: Partial<Record<ImportField, string | undefined>>,
  acts: StoredActivity[],
): StoredActivity[] {
  const byId = new Map(acts.map((a) => [a.id, a]));
  return rows
    .filter((row) => picks[row.index] !== "")
    .map((row) => {
      const stored = byId.get(picks[row.index]);
      if (!stored) return undefined;
      const next = { ...stored };
      for (const field of VALUE_FIELDS) {
        const source = sourceOf[field];
        if (!source) continue;
        const n = parseNumber(row.cells[parsed.headers.indexOf(source)] ?? "");
        if (n !== undefined) next[field] = n;
      }
      return next;
    })
    .filter((a): a is StoredActivity => a !== undefined);
}

/// The resolution of the rows' picks: first-come-first-served
/// de-duplication over the rows in CSV order.
export interface ResolvedPicks {
  /// Row index → activity id; `""` is an explicit skip.
  picks: Record<number, string>;
  /// Activity id → the first row index that claimed it — the picker
  /// disables an activity another row has claimed, so a duplicate cannot be
  /// created by hand.
  claimedBy: Record<string, number>;
}

/// First-come-first-served de-duplication, in one ordered pass over the
/// rows in CSV order: an activity is claimed by the first row that matches
/// it, and a later row whose match is already taken is set to skip. Manual
/// picks are always honoured.
export function resolvePicks(
  rows: ImportRow[],
  manual: Record<number, string> = {},
): ResolvedPicks {
  const claimed = new Set<string>();
  const claimedBy: Record<string, number> = {};
  const picks: Record<number, string> = {};
  for (const row of rows) {
    const picked = manual[row.index];
    const exact = row.candidates.length === 1 ? row.candidates[0].id : "";
    const pick =
      picked !== undefined ? picked : exact && !claimed.has(exact) ? exact : "";
    if (pick && !claimed.has(pick)) {
      claimed.add(pick);
      claimedBy[pick] = row.index;
    }
    picks[row.index] = pick;
  }
  return { picks, claimedBy };
}

/// The number of time-nearest activities a row's picker offers — a hard
/// bound, because the real activity list runs into the thousands; only the
/// nearest few are ever rendered per row.
export const NEAREST = 6;

function minuteTime(minute: string): number {
  const [date, time] = minute.split(" ");
  const [y, m, d] = date.split("-").map(Number);
  const [hh, mm] = (time ?? "00:00").split(":").map(Number);
  return Date.UTC(y, m - 1, d, hh, mm);
}

/// The `n` activities nearest to the row's minute, closest first — the
/// suggestion pool for the row's picker. Ties break on the stored minute
/// and then the id, so the order is stable.
export function nearest(
  minute: string,
  acts: Matchable[],
  n: number = NEAREST,
): Matchable[] {
  if (!minute) return [];
  const t = minuteTime(minute);
  return acts
    .map((a) => ({ a, diff: Math.abs(minuteTime(localMinute(a)) - t) }))
    .sort(
      (x, y) =>
        x.diff - y.diff ||
        localMinute(x.a).localeCompare(localMinute(y.a)) ||
        x.a.id.localeCompare(y.a.id),
    )
    .slice(0, n)
    .map((x) => x.a);
}

/// How a row stands against the activity list: an exact match, no match, or
/// an ambiguous one (two-or-more activities in the minute). Zero and many
/// are surfaced to the rider as resolvable picker states, not errors.
export type RowStatus = "matched" | "unmatched" | "ambiguous";

/// One CSV row, matched: its cells, its identity for the preview label, its
/// match key, and the activities whose local minute equals it.
export interface ImportRow {
  /// The row's position in the CSV — the de-duplication order.
  index: number;
  cells: string[];
  /// The start column's cell, raw.
  start: string;
  /// The title column's cell.
  title: string;
  /// The row's match key: the CSV wall clock floored to the minute.
  minute: string;
  status: RowStatus;
  /// The activities whose local minute equals the row's (0, 1, or many).
  candidates: Matchable[];
}

/// Match every row against the activity list, in CSV order. The mapping is
/// header → field; only the `start` and `title` columns drive it.
export function matchRows(
  parsed: ParsedCsv,
  mapping: Record<string, ImportField | undefined>,
  acts: Matchable[],
): ImportRow[] {
  const startCol = parsed.headers.findIndex((h) => mapping[h] === "start");
  const titleCol = parsed.headers.findIndex((h) => mapping[h] === "title");
  return parsed.rows.map((cells, index) => {
    const start = startCol >= 0 ? (cells[startCol] ?? "") : "";
    const minute = csvMinute(start);
    const candidates = acts.filter((a) => localMinute(a) === minute);
    const status: RowStatus =
      candidates.length === 0
        ? "unmatched"
        : candidates.length === 1
          ? "matched"
          : "ambiguous";
    return {
      index,
      cells,
      start,
      title: titleCol >= 0 ? (cells[titleCol] ?? "") : `Row ${index + 1}`,
      minute,
      status,
      candidates,
    };
  });
}
