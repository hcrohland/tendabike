import { describe, expect, it } from "vitest";
import {
  autoMap,
  defaultMapping,
  localMinute,
  nearest,
  matchRows,
  parseCsv,
  parseNumber,
  commitActivities,
  resolvePicks,
  type ImportRow,
  type Matchable,
  type StoredActivity,
} from "./csvimport";

/// A Garmin-shaped export: German start/title headers, a German thousands
/// separator in the distance, and a quoted title containing a comma and a
/// newline (RFC-4180 quoting).
const GARMIN_CSV = [
  "Datum,Title,Distanz,Negativer Höhenunterschied",
  '2026-12-01 08:30:00,"Morning Ride, fast",25.400,240',
  "",
  '2026-12-03 12:00:00,"Lunch ""Loop""",12.100,120',
].join("\n");

describe("parseCsv", () => {
  it("splits the header row from the data rows", () => {
    const parsed = parseCsv(GARMIN_CSV);
    expect(parsed.headers).toEqual([
      "Datum",
      "Title",
      "Distanz",
      "Negativer Höhenunterschied",
    ]);
    expect(parsed.rows).toHaveLength(2);
  });

  it("honours RFC-4180 quoting: commas and embedded quotes stay inside the cell", () => {
    const parsed = parseCsv(GARMIN_CSV);
    expect(parsed.rows[0][1]).toBe("Morning Ride, fast");
    expect(parsed.rows[1][1]).toBe('Lunch "Loop"');
  });

  it("skips empty lines", () => {
    const parsed = parseCsv(GARMIN_CSV);
    expect(parsed.rows.map((r) => r[0])).toEqual([
      "2026-12-01 08:30:00",
      "2026-12-03 12:00:00",
    ]);
  });

  it("handles a header-only export gracefully", () => {
    const parsed = parseCsv("Datum,Title");
    expect(parsed.headers).toEqual(["Datum", "Title"]);
    expect(parsed.rows).toEqual([]);
  });
});

describe("parseNumber", () => {
  it("strips dot thousands separators and parses as integer", () => {
    expect(parseNumber("25.400")).toBe(25400);
    expect(parseNumber("240")).toBe(240);
    expect(parseNumber("1.234.567")).toBe(1234567);
  });

  it("returns undefined for a cell that is not a number", () => {
    expect(parseNumber("")).toBeUndefined();
    expect(parseNumber("abc")).toBeUndefined();
  });
});

describe("autoMap", () => {
  it("detects the German and English aliases of every importable field", () => {
    expect(autoMap("Datum")).toBe("start");
    expect(autoMap("Date")).toBe("start");
    expect(autoMap("Titel")).toBe("title");
    expect(autoMap("Title")).toBe("title");
    expect(autoMap("climb")).toBe("climb");
    expect(autoMap("Negativer Höhenunterschied")).toBe("descend");
    expect(autoMap("Abstieg gesamt")).toBe("descend");
    expect(autoMap("Total Descent")).toBe("descend");
    expect(autoMap("Distanz")).toBe("distance");
    expect(autoMap("Distance")).toBe("distance");
    expect(autoMap("Zeit")).toBe("time");
    expect(autoMap("Dauer")).toBe("duration");
    expect(autoMap("Duration")).toBe("duration");
    expect(autoMap("Kalorien")).toBe("energy");
    expect(autoMap("Energy")).toBe("energy");
    expect(autoMap("Calories")).toBe("energy");
  });

  it("leaves an unknown column unmapped", () => {
    expect(autoMap("Höhenmeter bergauf")).toBeUndefined();
    expect(autoMap("Notizen")).toBeUndefined();
  });
});

describe("defaultMapping", () => {
  it("maps every header onto its auto-detected field", () => {
    const parsed = parseCsv(GARMIN_CSV);
    expect(defaultMapping(parsed.headers)).toEqual({
      Datum: "start",
      Title: "title",
      Distanz: "distance",
      "Negativer Höhenunterschied": "descend",
    });
  });
});
/// An activity as the matcher sees it: `start` is the instant, `utc_offset`
/// the stored offset in seconds east of UTC — the wall clock the minute-match
/// rule reads is the instant expressed in that offset.
function act(id: string, start: string, utcOffset: number): Matchable {
  return { id, name: id, start: new Date(start), utc_offset: utcOffset };
}

const TWO_HOURS = 2 * 60 * 60;

describe("localMinute", () => {
  it("expresses the stored start in the stored offset, floored to the minute", () => {
    // 06:30Z at +02:00 is the wall clock 08:30.
    expect(localMinute(act("a", "2026-12-01T06:30:45Z", TWO_HOURS))).toBe(
      "2026-12-01 08:30",
    );
  });

  it("handles negative offsets", () => {
    // 13:30Z at -05:00 is the wall clock 08:30.
    expect(localMinute(act("a", "2026-12-01T13:30:00Z", -5 * 3600))).toBe(
      "2026-12-01 08:30",
    );
  });
});

describe("matchRows", () => {
  const parsed = parseCsv(
    [
      "Datum,Title",
      "2026-12-01 08:30:45,Morning Ride",
      "2026-12-03 12:00:00,Lunch Loop",
      "2026-12-09 10:00:00,Ghost Ride",
      "2026-12-06 09:15:00,Twinstar",
    ].join("\n"),
  );
  const mapping = { Datum: "start", Title: "title" } as Record<
    string,
    "start" | "title" | undefined
  >;
  const acts = [
    // Wall clock 08:30 at +02:00 — matches row 1 down to the minute even
    // though the row's seconds are 45.
    act("a1", "2026-12-01T06:30:00Z", TWO_HOURS),
    // The same instant as a1 but stored at +01:00: its wall clock is 07:30,
    // so it does NOT match the 08:30 row — the stored offset decides.
    act("a1b", "2026-12-01T06:30:00Z", 3600),
    act("a2", "2026-12-03T11:00:00Z", TWO_HOURS),
    // Two activities share the minute 09:15 — ambiguous.
    act("a4", "2026-12-06T07:15:00Z", TWO_HOURS),
    act("a5", "2026-12-06T07:15:30Z", TWO_HOURS),
  ];

  it("matches a row to the activity whose stored-offset minute equals it", () => {
    const rows = matchRows(parsed, mapping, acts);
    expect(rows[0].status).toBe("matched");
    expect(rows[0].candidates.map((c) => c.id)).toEqual(["a1"]);
    expect(rows[0].minute).toBe("2026-12-01 08:30");
  });

  it("reports zero matches as unmatched, resolvable rather than fatal", () => {
    const rows = matchRows(parsed, mapping, acts);
    expect(rows[2].status).toBe("unmatched");
    expect(rows[2].candidates).toEqual([]);
  });

  it("reports two-or-more matches as ambiguous", () => {
    const rows = matchRows(parsed, mapping, acts);
    expect(rows[3].status).toBe("ambiguous");
    expect(rows[3].candidates.map((c) => c.id)).toEqual(["a4", "a5"]);
  });

  it("carries the row's start and title cells for the preview label", () => {
    const rows = matchRows(parsed, mapping, acts);
    expect(rows[0].start).toBe("2026-12-01 08:30:45");
    expect(rows[0].title).toBe("Morning Ride");
  });

  it("leaves every row unmatched when the start column is unmapped", () => {
    const rows = matchRows(parsed, {}, acts);
    expect(rows.every((r) => r.status === "unmatched")).toBe(true);
  });

  it("keeps one row per CSV row, in CSV order", () => {
    const rows = matchRows(parsed, mapping, acts);
    expect(rows.map((r) => r.index)).toEqual([0, 1, 2, 3]);
  });
});

describe("nearest", () => {
  // A pool of 8 activities around the row's minute (wall clocks at +02:00).
  const pool: Matchable[] = [
    act("n1", "2026-12-01T06:30:00Z", TWO_HOURS), // 08:30 — exact
    act("n2", "2026-12-01T06:31:00Z", TWO_HOURS), // 08:31
    act("n3", "2026-12-01T06:29:00Z", TWO_HOURS), // 08:29
    act("n4", "2026-12-01T07:30:00Z", TWO_HOURS), // 09:30
    act("n5", "2026-11-30T23:00:00Z", TWO_HOURS), // 01:00 next day-1
    act("n6", "2026-12-02T10:00:00Z", TWO_HOURS), // far
    act("n7", "2026-12-03T10:00:00Z", TWO_HOURS), // farther
    act("n8", "2026-12-04T10:00:00Z", TWO_HOURS), // farthest
  ];

  it("offers the nearest activities closest first", () => {
    // n2 (08:31) and n3 (08:29) tie at one minute; the tie breaks on the
    // stored minute, so the earlier one leads.
    expect(nearest("2026-12-01 08:30", pool).map((a) => a.id)).toEqual([
      "n1",
      "n3",
      "n2",
      "n4",
      "n5",
      "n6",
    ]);
  });

  it("bounds the pool at the nearest few — a hard cap for large lists", () => {
    expect(nearest("2026-12-01 08:30", pool)).toHaveLength(6);
  });

  it("offers nothing for a row without a minute", () => {
    expect(nearest("", pool)).toEqual([]);
  });
});

describe("resolvePicks", () => {
  function row(index: number, candidates: Matchable[]): ImportRow {
    return {
      index,
      cells: [],
      start: "",
      title: "",
      minute: "",
      status: candidates.length === 1 ? "matched" : "unmatched",
      candidates,
    };
  }
  const a1 = act("a1", "2026-12-01T06:30:00Z", TWO_HOURS);
  const a2 = act("a2", "2026-12-03T11:00:00Z", TWO_HOURS);

  it("claims an activity for the first row that matches it", () => {
    const { picks, claimedBy } = resolvePicks([row(0, [a1])]);
    expect(picks[0]).toBe("a1");
    expect(claimedBy["a1"]).toBe(0);
  });

  it("sets a later duplicate row to skip — first-come-first-served", () => {
    const { picks, claimedBy } = resolvePicks([row(0, [a1]), row(1, [a1])]);
    expect(picks[0]).toBe("a1");
    expect(picks[1]).toBe("");
    expect(claimedBy["a1"]).toBe(0);
  });

  it("skips an ambiguous row until the rider points it", () => {
    const { picks } = resolvePicks([row(0, [a1, a2])]);
    expect(picks[0]).toBe("");
  });

  it("honours a manual pick — re-pointing a row at one candidate", () => {
    const { picks } = resolvePicks([row(0, [a1, a2])], { 0: "a2" });
    expect(picks[0]).toBe("a2");
  });

  it("honours a manual pick even where the auto-match would skip", () => {
    const { picks } = resolvePicks([row(0, [a1]), row(1, [a1])], { 1: "a1" });
    // The manual pick is honoured; the claim stays with the first row.
    expect(picks[0]).toBe("a1");
    expect(picks[1]).toBe("a1");
  });
});

describe("commitActivities", () => {
  /// The stored activities the commit composes from: full objects — the
  /// matcher's view plus the fields the wire carries.
  function storedAct(
    id: string,
    overrides: Record<string, unknown> = {},
  ): StoredActivity {
    return {
      id,
      name: id,
      start: new Date("2026-12-01T06:30:00Z"),
      utc_offset: TWO_HOURS,
      user_id: 1,
      what: 301,
      climb: 100,
      descend: 80,
      distance: 12000,
      duration: 3600,
      energy: 500,
      ...overrides,
    };
  }

  const parsed = parseCsv(
    [
      "Datum,Title,climb,Negativer Höhenunterschied,Distanz",
      // Row 0's start cell carries seconds (08:30:45) — the minute rule
      // matches it to the stored start (wall clock 08:30), and the commit
      // must keep the stored one.
      "2026-12-01 08:30:45,Morning Ride,250,240,25.400",
      "2026-12-03 12:00:00,Lunch Loop,110,120,12.100",
    ].join("\n"),
  );
  const sourceOf = {
    start: "Datum",
    title: "Title",
    climb: "climb",
    descend: "Negativer Höhenunterschied",
    distance: "Distanz",
  } as Record<string, string | undefined>;
  const stored = [storedAct("a0"), storedAct("a1")];
  const rows = matchRows(parsed, defaultMapping(parsed.headers), stored);

  it("composes the full activity: the stored activity with the mapped values written in", () => {
    expect(
      commitActivities(rows, { 0: "a0", 1: "a1" }, parsed, sourceOf, stored),
    ).toEqual([
      { ...stored[0], climb: 250, descend: 240, distance: 25400 },
      { ...stored[1], climb: 110, descend: 120, distance: 12100 },
    ]);
  });

  it("keeps the stored value for a field with no CSV column", () => {
    const [committed] = commitActivities(
      rows,
      { 0: "a0" },
      parsed,
      sourceOf,
      stored,
    );
    // No energy column in the export: the stored value rides along.
    expect(committed.energy).toBe(500);
    expect(committed.duration).toBe(3600);
  });

  it("keeps the stored value for an unparseable cell rather than crashing", () => {
    const bad = parseCsv("Datum,climb\n2026-12-01 08:30:00,abc");
    const badRows = matchRows(bad, defaultMapping(bad.headers), [
      storedAct("a0"),
    ]);
    const [committed] = commitActivities(
      badRows,
      { 0: "a0" },
      bad,
      { climb: "climb" },
      [storedAct("a0")],
    );
    // The garbage cell is out; the stored climb stays.
    expect(committed.climb).toBe(100);
  });

  it("composes start from the stored activity — the client enforces its immutability", () => {
    const [committed] = commitActivities(
      rows,
      { 0: "a0" },
      parsed,
      sourceOf,
      stored,
    );
    // The CSV start cell reads 08:30:45; the stored start (wall clock
    // 08:30:00) is the matching anchor and never changes.
    expect(committed.start.getTime()).toBe(
      new Date("2026-12-01T06:30:00Z").getTime(),
    );
  });

  it("omits skipped rows", () => {
    const committed = commitActivities(
      rows,
      { 0: "a0", 1: "" },
      parsed,
      sourceOf,
      stored,
    );
    expect(committed).toHaveLength(1);
    expect(committed[0].id).toBe("a0");
  });
});
