import { fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { beforeEach, describe, expect, it, vi } from "vitest";
import Import from "./Import.svelte";
import { activities } from "../lib/activity";
import { resp, stubFetch, summary } from "../test/helpers";

/// A Garmin-shaped export: one row matches the seeded activity by the
/// minute rule (wall clock 08:30 at +02:00), one matches nothing.
const CSV = [
  "Datum,Title,climb,Distanz",
  "2026-12-01 08:30:00,Morning Ride,250,25.400",
  "2026-12-03 12:00:00,Ghost Ride,110,12.100",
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
/// the app's stream frames do.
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
    ...overrides,
  };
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
    // The row's picker offers skip plus the nearest activities, in
    // date — title order.
    const options = Array.from(document.querySelectorAll("option"));
    expect(options.map((o) => o.textContent)).toContain(
      "2026-12-01 08:30 — Morning Ride",
    );
    expect(options.map((o) => o.textContent)).toContain("Skip");
  });

  it("commits the resolved rows to the commit endpoint", async () => {
    render(Import, { open: true });
    await upload();
    await waitFor(() =>
      expect(document.body.textContent).toMatch(/1\s*will import/),
    );
    fireEvent.click(screen.getByText("Import 1 rows"));
    await waitFor(() => expect(fetchMock).toHaveBeenCalled());
    const [url, option] = fetchMock.mock.calls[0];
    expect(url).toBe("/api/activ/import");
    expect(option.method).toBe("POST");
    expect(JSON.parse(option.body)).toEqual({
      rows: [{ activity_id: "a1", values: { climb: 250, distance: 25400 } }],
    });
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
    // The commit carries only the row that stayed.
    fireEvent.click(screen.getByText("Import 1 rows"));
    await waitFor(() => expect(fetchMock).toHaveBeenCalled());
    const [, option] = fetchMock.mock.calls[0];
    expect(JSON.parse(option.body)).toEqual({
      rows: [{ activity_id: "a1", values: { climb: 250, distance: 25400 } }],
    });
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
    // The commit carries the surviving row's values.
    fireEvent.click(screen.getByText("Import 1 rows"));
    await waitFor(() => expect(fetchMock).toHaveBeenCalled());
    const [, option] = fetchMock.mock.calls[0];
    expect(JSON.parse(option.body)).toEqual({
      rows: [{ activity_id: "a1", values: { climb: 260 } }],
    });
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
