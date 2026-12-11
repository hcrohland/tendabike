<!--
	PROTOTYPE — variant C: the field-first chips (iteration 3).

	Plan: three variants of the CSV import preview flow (column mapping for
	any updatable value, not just climb/descend), switchable via ?variant=,
	mounted on the existing /activities route. This is variant C — the chip
	alternative to variant B's table: the same field-first mapping (each
	activity field draws from one CSV column), but laid out with the chip
	design used everywhere. The field mapping is a row of chip-styled
	selects; each CSV row is a card whose header is its start + title and
	whose values are a grid of real Chips (bold value + label), with the
	Activity match select and duplicate flag in the header. Throwaway; no
	commit (stubbed).
-->

<script lang="ts">
  import Chip from "../../Widgets/Chip.svelte";
  import NeutralButton from "../../Widgets/NeutralButton.svelte";
  import MappingChip from "./MappingChip.svelte";
  import { fmtNumber, fmtSeconds } from "../../lib/utils";
  import {
    SAMPLE_CSV,
    FIELDS,
    parseCsv,
    autoMap,
    matchRows,
    parseNumber,
    nearest,
    type Field,
    type ImportRow,
    type ParsedCsv,
  } from "./data";

  /// How many time-nearest activities the per-row Activity select offers — a
  /// hard bound, because the real activity list can run into the thousands;
  /// only the nearest few are ever rendered per row.
  const NEAREST = 6;

  /// The identity fields (start, title) — they lead the field-mapping card on
  /// their own row, mirroring the activity card's header.
  const IDENTITY_FIELDS: Field[] = FIELDS.filter(
    (f) => f === "start" || f === "title",
  );

  /// The fields shown as metric chips (start and title lead the card instead).
  const METRIC_FIELDS: Field[] = FIELDS.filter(
    (f) => f !== "start" && f !== "title",
  );

  /// Compact unit labels mirroring ActCard's metric chips (↑m / ↓m / km / h /
  /// kJ), so the preview reads exactly like the activity cards.
  const CHIP_LABEL: Record<Field, string> = {
    start: "",
    title: "",
    climb: "↑m",
    descend: "↓m",
    distance: "km",
    time: "h",
    duration: "h",
    energy: "kJ",
  };

  let parsed = $state<ParsedCsv | undefined>();
  /// The CSV column each activity field draws from — the single source of
  /// truth, seeded by auto-detection on load. A CSV column feeds at most one
  /// field.
  let sourceOf = $state<Record<Field, string | undefined>>(
    Object.fromEntries(FIELDS.map((f) => [f, undefined])) as Record<
      Field,
      string | undefined
    >,
  );
  /// rowIndex -> activity id; "" is an explicit skip.
  let picks = $state<Record<number, string>>({});
  let committed = $state(false);

  /// The header -> field mapping `matchRows` expects, inverted from
  /// `sourceOf`.
  let mapping = $derived.by(() => {
    const m: Record<string, Field | undefined> = {};
    for (const f of FIELDS) {
      const src = sourceOf[f];
      if (src) m[src] = f;
    }
    return m;
  });

  let rows: ImportRow[] = $derived(parsed ? matchRows(parsed, mapping) : []);

  /// Each row's effective pick, computed in ONE ordered pass: an activity is
  /// claimed by the FIRST row that matches it, and a later row whose exact
  /// match is already taken is set to skip. Manual picks are always honoured;
  /// the Activity dropdown disables an activity another row has claimed, so a
  /// duplicate cannot be made by hand.
  let effectivePicks = $derived.by(() => {
    const claimed = new Set<string>();
    const byRow: Record<number, string> = {};
    for (const row of rows) {
      const manual = picks[row.index];
      const exact = row.candidates.length === 1 ? row.candidates[0].id : "";
      let pick: string;
      if (manual !== undefined) {
        pick = manual;
      } else {
        pick = exact && !claimed.has(exact) ? exact : "";
      }
      if (pick) claimed.add(pick);
      byRow[row.index] = pick;
    }
    return byRow;
  });

  /// The first row (in order) to claim each activity, so every other row's
  /// dropdown can disable it — an activity is selectable only once.
  let claimedBy = $derived.by(() => {
    const map: Record<string, number> = {};
    for (const row of rows) {
      const p = effectivePicks[row.index];
      if (p && !(p in map)) map[p] = row.index;
    }
    return map;
  });

  const accepted = $derived(rows.filter((r) => effectivePicks[r.index] !== ""));
  const skipped = $derived(rows.length - accepted.length);

  function loadSample() {
    const p = parseCsv(SAMPLE_CSV);
    parsed = p;
    sourceOf = Object.fromEntries(
      FIELDS.map((f) => [f, p.headers.find((h) => autoMap(h) === f)]),
    ) as Record<Field, string | undefined>;
    picks = {};
    committed = false;
  }

  function commit() {
    // PROTOTYPE stub.
    committed = true;
  }

  /// Global cancel: discard the whole import and return to the file prompt.
  function cancel() {
    parsed = undefined;
    picks = {};
    committed = false;
  }

  /// The CSV columns field `f` may draw from: every header not already drawn
  /// by another field (so a CSV column feeds at most one field).
  function sourceOptions(f: Field): string[] {
    const taken = new Set(
      Object.entries(sourceOf)
        .filter(([g]) => g !== f)
        .map(([, s]) => s),
    );
    return (parsed?.headers ?? []).filter((h) => !taken.has(h));
  }

  /// The value field `f` shows for a row: drawn from its CSV column, parsed
  /// for numeric fields, raw for start/title; "—" when the field has no
  /// source.
  function fieldValue(row: ImportRow, f: Field): string {
    const src = sourceOf[f];
    if (!src || !parsed) return "—";
    const raw = row.cells[parsed.headers.indexOf(src)] ?? "";
    if (f === "start" || f === "title") return raw;
    const n = parseNumber(raw);
    return n === undefined ? raw : String(n);
  }

  /// The chip value for a field, formatted the way ActCard formats the same
  /// metric: distance in km (metres ÷ 1000, rounded), time-like fields via
  /// fmtSeconds, the rest via fmtNumber. "-" when the field has no CSV
  /// column, matching ActCard's "-" fallback for a missing value.
  function chipValue(row: ImportRow, f: Field): string {
    const src = sourceOf[f];
    if (!src || !parsed) return "-";
    const raw = row.cells[parsed.headers.indexOf(src)] ?? "";
    const n = parseNumber(raw);
    if (n === undefined) return raw || "-";
    if (f === "distance") return fmtNumber(Math.round(n / 1000));
    if (f === "time" || f === "duration") return fmtSeconds(n);
    return fmtNumber(n);
  }
</script>

<div class="p-4 max-w-4xl mx-auto">
  {#if !parsed}
    <div class="tb-surface-primary rounded-lg p-6 text-center">
      <p class="mb-4">Load the sample Garmin export to explore this variant.</p>
      <NeutralButton onclick={loadSample}>Load sample export</NeutralButton>
    </div>
  {:else if committed}
    <div class="tb-surface-primary rounded-lg p-6 text-center">
      Committed {accepted.length} rows (prototype stub — nothing was sent).
      <div class="mt-4">
        <NeutralButton onclick={() => (committed = false)}>Back</NeutralButton>
      </div>
    </div>
  {:else}
    <!-- Horizontal summary bar -->
    <div
      class="tb-surface-primary rounded-lg border p-3 mb-4 flex flex-wrap items-center gap-x-6 gap-y-2 text-sm"
    >
      <span class="tb-text-heading font-semibold">Import</span>
      <span>
        <b class="tb-text-strong">{rows.length}</b>
        <span class="tb-text-muted">parsed</span>
      </span>
      <span class="text-green-600 dark:text-green-400">
        <b>{accepted.length}</b> will import
      </span>
      <span class="tb-text-muted">
        <b>{skipped}</b> skipped
      </span>
      <div class="ml-auto flex items-center gap-2">
        <NeutralButton onclick={cancel}>Cancel</NeutralButton>
        <NeutralButton onclick={commit} disabled={accepted.length === 0}>
          Commit {accepted.length} rows
        </NeutralButton>
      </div>
    </div>

    <!-- Field mapping: mirrors the activity card — the identity fields
         (start, title) on their own first row, the metric fields in the grid
         below. Each chip is the field label above the CSV-column select that
         feeds it. -->
    <div class="tb-surface-secondary rounded-lg border p-3 mb-4">
      <!-- Field-mapping heading inlined with the identity chips: heading on
           the left, Start time + Title on the right (second half) -->
      <div class="flex items-center justify-between gap-2 mb-1 sm:mb-2">
        <div class="tb-text-muted text-xs">
          Field mapping — pick the CSV column that feeds each field
        </div>
        <div class="grid grid-cols-2 gap-1 sm:gap-2 w-1/2 shrink-0">
          {#each IDENTITY_FIELDS as f}
            <MappingChip
              field={f}
              value={sourceOf[f] ?? ""}
              options={sourceOptions(f)}
              onchange={(v) => (sourceOf[f] = v === "" ? undefined : v)}
            />
          {/each}
        </div>
      </div>

      <!-- Metric fields -->
      <div class="grid grid-cols-3 sm:grid-cols-6 gap-1 sm:gap-2">
        {#each METRIC_FIELDS as f}
          <MappingChip
            field={f}
            value={sourceOf[f] ?? ""}
            options={sourceOptions(f)}
            onchange={(v) => (sourceOf[f] = v === "" ? undefined : v)}
          />
        {/each}
      </div>
    </div>

    <!-- One card per CSV row -->
    <div class="flex flex-col gap-3">
      {#each rows as row}
        <div class="tb-surface-primary rounded-lg border p-3">
          <!-- Header: the row's identity (start — title) and its match
               select side by side; the select sits at the top of the card,
               ahead of the metric chips -->
          <div class="flex flex-wrap items-center justify-between gap-2 mb-3">
            <div class="min-w-0 tb-text-heading">
              <span class="text-sm">{fieldValue(row, "start")}</span>
              <span> — </span>
              <span class="text-sm font-bold wrap-break-word">
                {fieldValue(row, "title")}
              </span>
            </div>
            <div class="flex items-center gap-2 shrink-0">
              <select
                class="tb-fill border tb-border rounded-lg text-sm p-1 font-medium"
                value={effectivePicks[row.index]}
                onchange={(e) =>
                  (picks[row.index] = (
                    e.currentTarget as HTMLSelectElement
                  ).value)}
              >
                <option value="">skip</option>
                {#each nearest(row.minute, NEAREST) as a}
                  <!-- An activity another row already claimed is not
                       selectable — each activity matches only once. -->
                  <option
                    value={a.id}
                    disabled={a.id in claimedBy &&
                      claimedBy[a.id] !== row.index}
                  >
                    {a.localMinute} — {a.name}
                  </option>
                {/each}
              </select>
            </div>
          </div>

          <!-- Metrics: a grid of chips, one per field, formatted as ActCard
               formats them; a field with no CSV column shows "-". -->
          <div class="grid grid-cols-3 sm:grid-cols-6 gap-1 sm:gap-2">
            {#each METRIC_FIELDS as f}
              <Chip value={chipValue(row, f)} label={CHIP_LABEL[f]} />
            {/each}
          </div>
        </div>
      {/each}
    </div>
  {/if}
</div>
