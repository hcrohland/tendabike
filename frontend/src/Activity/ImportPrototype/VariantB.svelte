<!--
	PROTOTYPE — variant B: the field-first workspace (iteration 3).

	Plan: three variants of the CSV import preview flow (column mapping for
	any updatable value, not just climb/descend), switchable via ?variant=,
	mounted on the existing /activities route. This is variant B, per the
	rider's feedback, with the mapping turned around: the table's columns are
	the ACTIVITY FIELDS, and each field's header carries a SELECT for which
	CSV column feeds it (seeded by auto-detection, changeable, "— none —"
	unfeeds it; a CSV column feeds at most one field). The MATCH (Activity)
	column is first and its select is styled as a control distinct from the
	data cells; each row's Activity select offers the time-nearest activities
	plus skip, so resolution happens in the table, not a side panel.
	Throwaway; no commit (stubbed).
-->

<script lang="ts">
  import { Badge } from "flowbite-svelte";
  import NeutralButton from "../../Widgets/NeutralButton.svelte";
  import {
    SAMPLE_CSV,
    FIELDS,
    FIELD_LABELS,
    parseCsv,
    autoMap,
    matchRows,
    parseNumber,
    nearest,
    type Field,
    type ImportRow,
    type ParsedCsv,
  } from "./data";

  /// How many time-nearest activities the per-row select offers.
  const NEAREST = 5;

  let parsed = $state<ParsedCsv | undefined>();
  /// The CSV column each activity field draws from — the single source of
  /// truth. Seeded by auto-detection on load; the rider changes a field's
  /// source through its header select. A CSV column feeds at most one field.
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

  /// The row's current pick: the rider's choice, else the default — a
  /// pre-fill ONLY on an exact-minute match (one candidate); ambiguous rows
  /// and rows with no match start as a skip, the nearest activities being a
  /// suggestion in the dropdown, not a pre-selected pick.
  function pickOf(row: ImportRow): string {
    if (picks[row.index] !== undefined) return picks[row.index];
    return row.candidates.length === 1 ? row.candidates[0].id : "";
  }

  /// Rows whose current pick duplicates an earlier row's pick — flagged,
  /// not blocked: the rider skips one of them.
  let dupFlags = $derived.by(() => {
    const first = new Set<string>();
    const flags = new Set<number>();
    for (const row of rows) {
      const p = pickOf(row);
      if (!p) continue;
      if (first.has(p)) flags.add(row.index);
      else first.add(p);
    }
    return flags;
  });

  const accepted = $derived(rows.filter((r) => pickOf(r) !== ""));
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

  /// The CSV columns field `f` may draw from: every header not already drawn
  /// by another field (so a CSV column feeds at most one field). The field's
  /// own current pick is always offered.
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
</script>

<div class="p-4">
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
      {#if dupFlags.size > 0}
        <span class="text-blue-600 dark:text-blue-400">
          <b>{dupFlags.size}</b> duplicate — skip one of each
        </span>
      {/if}
      <div class="ml-auto">
        <NeutralButton onclick={commit} disabled={accepted.length === 0}>
          Commit {accepted.length} rows
        </NeutralButton>
      </div>
    </div>

    <!-- The sheet — one column per activity field -->
    <div class="overflow-x-auto tb-surface-secondary rounded-lg border">
      <table class="min-w-full text-sm">
        <thead>
          <tr class="border-b tb-border">
            <th class="p-2 text-left whitespace-nowrap">
              <div class="font-medium">Activity</div>
            </th>
            {#each FIELDS as f}
              <th class="p-2 text-left whitespace-nowrap">
                <!-- The activity field, and the CSV column that feeds it.
                     The source select is a filled control, visually distinct
                     from the field label and the data cells. -->
                <div class="font-medium">{FIELD_LABELS[f]}</div>
                <select
                  class="mt-1 tb-fill border tb-border rounded text-xs p-1"
                  value={sourceOf[f] ?? ""}
                  onchange={(e) =>
                    (sourceOf[f] =
                      (e.currentTarget as HTMLSelectElement).value === ""
                        ? undefined
                        : ((e.currentTarget as HTMLSelectElement)
                            .value as string))}
                >
                  <option value="">— none —</option>
                  {#each sourceOptions(f) as h}
                    <option value={h}>{h}</option>
                  {/each}
                </select>
              </th>
            {/each}
          </tr>
        </thead>
        <tbody>
          {#each rows as row}
            <tr class="border-b tb-border-faint">
              <td class="p-2 whitespace-nowrap">
                <div class="flex items-center gap-2">
                  <select
                    class="tb-fill border tb-border rounded-lg text-sm p-1 font-medium"
                    value={pickOf(row)}
                    onchange={(e) =>
                      (picks[row.index] = (
                        e.currentTarget as HTMLSelectElement
                      ).value)}
                  >
                    <option value="">skip</option>
                    {#each nearest(row.minute, NEAREST) as a}
                      <option value={a.id}>{a.name} · {a.localMinute}</option>
                    {/each}
                  </select>
                  {#if dupFlags.has(row.index)}
                    <Badge color="blue">duplicate</Badge>
                  {/if}
                </div>
              </td>
              {#each FIELDS as f}
                <td class="p-2 whitespace-nowrap">{fieldValue(row, f)}</td>
              {/each}
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/if}
</div>
