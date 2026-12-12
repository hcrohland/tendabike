import {
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/svelte";
import { beforeEach, describe, expect, it, vi } from "vitest";
import Import from "./Import.svelte";
import { activities } from "../lib/activity";
import {
  IDENTITY_FIELDS,
  VALUE_FIELDS,
  type ImportField,
} from "../lib/csvimport";
import { resp, stubFetch, summary } from "../test/helpers";

/// A Garmin-shaped export: one row matches the seeded activity by the
/// minute rule (wall clock 08:30 at +02:00), one matches nothing. The
/// distance column carries km and the time column hh:mm:ss — the export's
/// units, converted on the way in.
const CSV = [
  "Datum,Title,climb,Distanz,Zeit",
  "2026-12-01 08:30:00,Morning Ride,250,25.40,1:15:30",
  "2026-12-03 12:00:00,Ghost Ride,110,12.10,0:50:00",
].join("\n");

function csvFile(text = CSV) {
  return new File([text], "garmin.csv", { type: "text/csv" });
}

async function upload(text = CSV) {
  const input = document.querySelector('input[type="file"]')!;
  // Writable on purpose: Svelte's `bind:files` writes the state back to the
  // element, and jsdom's `files` is getter-only by default.
  Object.defineProperty(input, "files", {
    value: [csvFile(text)],
    writable: true,
    configurable: true,
  });
  await fireEvent.change(input);
}

/// Raw wire data, `any`-typed so it passes the `setMap` type check the way
/// the app's stream frames do. The stored activity carries values on every
/// field, so the preview can tell stored values from imported ones.
function actData(overrides: Record<string, unknown> = {}): any {
  return {
    id: "a1",
    user_id: 1,
    what: 301,
    name: "Morning Ride",
    // The wire start carries the stored offset (+02:00): the wall clock the
    // minute rule reads is 2026-12-01 08:30.
    start: "2026-12-01T08:30:00+02:00",
    climb: 100,
    descend: 80,
    distance: 12000,
    time: 3600,
    duration: 3600,
    energy: 500,
    ...overrides,
  };
}

/// The full activity object the commit composes from the stored activity:
/// the stored values, with the row's mapped cells written in through
/// `overrides`. The wire serializes the stored start (a Date) as a UTC
/// instant; the stored offset rides as its own field — the update lane does
/// not touch the stored offset.
function committed(overrides: Record<string, unknown> = {}): any {
  return {
    id: "a1",
    user_id: 1,
    what: 301,
    name: "Morning Ride",
    start: "2026-12-01T06:30:00.000Z",
    utc_offset: 7200,
    count: 1,
    climb: 100,
    descend: 80,
    distance: 12000,
    time: 3600,
    duration: 3600,
    energy: 500,
    ...overrides,
  };
}

/// The preview card of the row matched to the seeded activity — the one
/// whose header carries its title.
function matchedCard(): HTMLElement {
  return screen
    .getByText("Morning Ride")
    .closest(".tb-surface-primary") as HTMLElement;
}

/// The mapping card's select for a field, by position: the card leads with
/// the identity fields (start, title), then the value fields in
/// VALUE_FIELDS order — ahead of the row pickers.
function mappingSelect(field: ImportField): HTMLSelectElement {
  const position = [...IDENTITY_FIELDS, ...VALUE_FIELDS].indexOf(field);
  return document.querySelectorAll("select")[position];
}

/// Point a field's mapping select at a CSV column — the manual mapping the
/// rider gives the columns that do not auto-detect.
async function mapColumn(field: ImportField, column: string) {
  await fireEvent.change(mappingSelect(field), { target: { value: column } });
}

describe("Import", () => {
  let fetchMock: ReturnType<typeof vi.fn>;

  beforeEach(() => {
    activities.setMap([actData()]);
    fetchMock = stubFetch();
    fetchMock.mockResolvedValue(resp(summary(), 204));
  });

  it("parses the upload in-browser and previews the rows", async () => {
    render(Import, { open: true });
    await upload();
    // The parse is a file-read + parse in a later microtask — wait for it.
    await waitFor(() =>
      expect(document.body.textContent).toMatch(/2\s*parsed/),
    );
    // The summary bar: one row will import, the unmatched one is skipped.
    expect(document.body.textContent).toMatch(/1\s*will import/);
    expect(document.body.textContent).toMatch(/1\s*skipped/);
    // The preview shows the row's identity and its parsed values.
    expect(document.body.textContent).toContain("Morning Ride");
    expect(document.body.textContent).toContain("Ghost Ride");
    expect(document.body.textContent).toContain("250");
    // The field-mapping card labels the fields.
    expect(document.body.textContent).toContain("Climb (m)");
    expect(document.body.textContent).toContain("Distance (m)");
    // The unit-unsafe columns do not auto-detect: the distance mapping
    // starts empty, for the rider to set by hand.
    expect(mappingSelect("distance").value).toBe("");
    expect(mappingSelect("climb").value).toBe("climb");
    // The row's picker offers skip plus the nearest activities, in
    // date — title order.
    const options = Array.from(document.querySelectorAll("option"));
    expect(options.map((o) => o.textContent)).toContain(
      "2026-12-01 08:30 — Morning Ride",
    );
    expect(options.map((o) => o.textContent)).toContain("Skip");
  });

  it("commits the matched activity as a full object to the unified lane", async () => {
    render(Import, { open: true });
    await upload();
    await waitFor(() =>
      expect(document.body.textContent).toMatch(/1\s*will import/),
    );
    // The rider maps the unit-unsafe columns by hand.
    await mapColumn("distance", "Distanz");
    await mapColumn("time", "Zeit");
    fireEvent.click(screen.getByText("Import 1 rows"));
    await waitFor(() => expect(fetchMock).toHaveBeenCalled());
    const [url, option] = fetchMock.mock.calls[0];
    expect(url).toBe("/api/activ");
    expect(option.method).toBe("PUT");
    // The N matched activities as full objects: the stored activity with
    // the mapped CSV values written in — climb 250, the km distance as
    // metres (25.40 → 25400) and the hh:mm:ss time as seconds
    // (1:15:30 → 4530) — every other field the stored value.
    expect(JSON.parse(option.body)).toEqual([
      committed({ climb: 250, distance: 25400, time: 4530 }),
    ]);
  });

  it("previews the full post-import activity: stored values on unchanged fields, tint + old-value badge on changed", async () => {
    render(Import, { open: true });
    await upload();
    await waitFor(() =>
      expect(document.body.textContent).toMatch(/1\s*will import/),
    );
    await mapColumn("distance", "Distanz");
    await mapColumn("time", "Zeit");
    const card = matchedCard();
    // The mapped fields carry their imported values, flagged as changed:
    // the accent tint in place of the uniform fill, plus the old-value
    // badge, aria-labelled for screen readers.
    const climbChip = within(card).getByText("250").closest(".relative")!;
    expect(climbChip.classList.contains("bg-blue-100")).toBe(true);
    expect(climbChip.classList.contains("tb-fill")).toBe(false);
    expect(within(card).getByLabelText("Changed — was 100").textContent).toBe(
      "100",
    );
    const distChip = within(card).getByText("25").closest(".relative")!;
    expect(distChip.classList.contains("bg-blue-100")).toBe(true);
    expect(within(card).getByLabelText("Changed — was 12").textContent).toBe(
      "12",
    );
    // The time field converts the export's clock time: 1:15:30 previews
    // as 1:15 against the stored 1:00.
    const timeChip = within(card).getByText("1:15").closest(".relative")!;
    expect(timeChip.classList.contains("bg-blue-100")).toBe(true);
    expect(within(card).getByLabelText("Changed — was 1:00").textContent).toBe(
      "1:00",
    );
    // The unmapped fields show their stored values — no dashes …
    expect(within(card).getByText("80")).toBeTruthy(); // descend
    // … the two 1:00 hits being the duration chip and the time chip's
    // old-value badge.
    expect(within(card).getAllByText("1:00")).toHaveLength(2); // time, duration
    expect(within(card).getByText("500")).toBeTruthy(); // energy
    expect(within(card).queryByText("-")).toBeNull();
    // … and carry no badge: nothing changed on them.
    const energyChip = within(card).getByText("500").closest(".relative")!;
    expect(energyChip.classList.contains("tb-fill")).toBe(true);
    expect(
      within(energyChip as HTMLElement).queryByLabelText(/^Changed/),
    ).toBeNull();
  });

  it("renders a skipped row as no-match: its header and picker, no value chips", async () => {
    render(Import, { open: true });
    await upload();
    await waitFor(() =>
      expect(document.body.textContent).toMatch(/2\s*parsed/),
    );
    const card = screen
      .getByText("Ghost Ride")
      .closest(".tb-surface-primary") as HTMLElement;
    // The row's own identity — the CSV start and title …
    expect(within(card).getByText("Ghost Ride")).toBeTruthy();
    expect(within(card).getByText("2026-12-03 12:00:00")).toBeTruthy();
    // … and its picker, standing on Skip …
    expect(within(card).getByText("Skip")).toBeTruthy();
    // … but no values at all: a skip is an unmatch, and nothing on the
    // card may read as "this will be applied".
    expect(within(card).queryByText("110")).toBeNull();
    expect(within(card).queryByText("↑m")).toBeNull();
    expect(within(card).queryByText("↓m")).toBeNull();
    expect(within(card).queryByText("km")).toBeNull();
    expect(within(card).queryByText("kJ")).toBeNull();
    expect(within(card).queryByLabelText(/^Changed/)).toBeNull();
  });

  it("restores a skipped row's values when the rider re-picks its activity", async () => {
    render(Import, { open: true });
    await upload();
    await waitFor(() =>
      expect(document.body.textContent).toMatch(/1\s*will import/),
    );
    const card = matchedCard();
    const rowSelect = Array.from(document.querySelectorAll("select")).find(
      (s) =>
        Array.from(s.options).some((o) =>
          o.textContent?.startsWith("2026-12-01 08:30 — Morning Ride"),
        ),
    )!;
    // Skip clears the match: the row's card loses its values …
    await fireEvent.change(rowSelect, { target: { value: "" } });
    await waitFor(() =>
      expect(document.body.textContent).toMatch(/2\s*skipped/),
    );
    expect(within(card).queryByText("250")).toBeNull();
    // … and re-picking the activity restores it: the values come back.
    await fireEvent.change(rowSelect, { target: { value: "a1" } });
    await waitFor(() =>
      expect(document.body.textContent).toMatch(/1\s*will import/),
    );
    expect(within(card).getByText("250")).toBeTruthy();
  });

  it("cancel discards the import", async () => {
    render(Import, { open: true });
    await upload();
    await waitFor(() =>
      expect(document.body.textContent).toMatch(/2\s*parsed/),
    );
    fireEvent.click(screen.getByText("Cancel"));
    // The modal closes and the import is discarded: the preview is gone.
    await waitFor(() =>
      expect(document.body.textContent).not.toMatch(/2\s*parsed/),
    );
  });

  it("handles a header-only export with a clear message", async () => {
    render(Import, { open: true });
    await upload("Datum,Title");
    await waitFor(() =>
      expect(document.body.textContent).toContain(
        "The file contains no activity rows.",
      ),
    );
  });

  it("skips a duplicate row and disables its activity for the later row", async () => {
    render(Import, { open: true });
    await upload(
      [
        "Datum,Title,climb",
        "2026-12-01 08:30:00,Morning Ride,250",
        "2026-12-01 08:30:30,Morning Ride again,260",
      ].join("\n"),
    );
    // First-come-first-served: the second row on the same minute is skipped.
    await waitFor(() =>
      expect(document.body.textContent).toMatch(/1\s*will import/),
    );
    expect(document.body.textContent).toMatch(/1\s*skipped/);
    // The auto-skipped row's match is cleared like a manual skip: its
    // card carries no values.
    const secondCard = screen
      .getByText("Morning Ride again")
      .closest(".tb-surface-primary") as HTMLElement;
    expect(within(secondCard).queryByText("↑m")).toBeNull();
    // The claimed activity is disabled in the later row's picker.
    const options = Array.from(document.querySelectorAll("option")).filter(
      (o) => o.value === "a1",
    );
    expect(options.length).toBeGreaterThanOrEqual(2);
    expect(options.some((o) => (o as HTMLOptionElement).disabled)).toBe(true);
  });

  it("drops a row from the import: it leaves the preview and the commit", async () => {
    render(Import, { open: true });
    await upload();
    await waitFor(() =>
      expect(document.body.textContent).toMatch(/2\s*parsed/),
    );
    // Drop the unmatched row out of the import.
    await fireEvent.click(screen.getByLabelText("Drop row: Ghost Ride"));
    // The row leaves the preview …
    await waitFor(() =>
      expect(document.body.textContent).not.toContain("Ghost Ride"),
    );
    // … and the summary counts follow: one row in the import, it will import.
    expect(document.body.textContent).toMatch(/1\s*parsed/);
    expect(document.body.textContent).toMatch(/1\s*will import/);
    expect(document.body.textContent).toMatch(/0\s*skipped/);
    // The commit carries only the row that stayed — as its full object,
    // with the rider's manual mappings applied.
    await mapColumn("distance", "Distanz");
    fireEvent.click(screen.getByText("Import 1 rows"));
    await waitFor(() => expect(fetchMock).toHaveBeenCalled());
    const [, option] = fetchMock.mock.calls[0];
    expect(JSON.parse(option.body)).toEqual([
      committed({ climb: 250, distance: 25400 }),
    ]);
  });

  it("dropping the first of two duplicate rows lets the second claim the activity", async () => {
    render(Import, { open: true });
    await upload(
      [
        "Datum,Title,climb",
        "2026-12-01 08:30:00,Morning Ride,250",
        "2026-12-01 08:30:30,Morning Ride again,260",
      ].join("\n"),
    );
    // First-come-first-served: the second row on the same minute is skipped.
    await waitFor(() =>
      expect(document.body.textContent).toMatch(/1\s*skipped/),
    );
    // Drop the claiming row …
    await fireEvent.click(screen.getByLabelText("Drop row: Morning Ride"));
    // … and the second row claims the activity: nothing is skipped any more.
    await waitFor(() =>
      expect(document.body.textContent).toMatch(/1\s*will import/),
    );
    expect(document.body.textContent).toMatch(/0\s*skipped/);
    // The commit carries the surviving row's values — composed onto the
    // stored activity: climb 260 from the row, every other field stored
    // (the export has no distance column, so the stored distance rides).
    fireEvent.click(screen.getByText("Import 1 rows"));
    await waitFor(() => expect(fetchMock).toHaveBeenCalled());
    const [, option] = fetchMock.mock.calls[0];
    expect(JSON.parse(option.body)).toEqual([committed({ climb: 260 })]);
  });

  it("skip keeps the row visible while drop removes it", async () => {
    render(Import, { open: true });
    await upload();
    await waitFor(() =>
      expect(document.body.textContent).toMatch(/2\s*parsed/),
    );
    const dropButtons = () => screen.getAllByLabelText(/^Drop row/);
    // Skip the matched row through its picker: the row stays in the preview,
    // its values are out of the commit.
    const rowSelect = Array.from(document.querySelectorAll("select")).find(
      (s) =>
        Array.from(s.options).some((o) =>
          o.textContent?.startsWith("2026-12-01 08:30 — Morning Ride"),
        ),
    )!;
    await fireEvent.change(rowSelect, { target: { value: "" } });
    expect(dropButtons()).toHaveLength(2);
    expect(document.body.textContent).toMatch(/2\s*skipped/);
    // Drop the row instead: it leaves the preview and the counts entirely.
    await fireEvent.click(dropButtons()[0]);
    await waitFor(() => expect(dropButtons()).toHaveLength(1));
    expect(document.body.textContent).toMatch(/1\s*parsed/);
  });
});
