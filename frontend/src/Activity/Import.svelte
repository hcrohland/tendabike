<!--
	The value import: the rider's CSV export is parsed, mapped, matched and
	previewed entirely in the browser (the client-derivative principle,
	ADR-0002); the commit posts the N matched activities as full objects —
	each the stored activity with the mapped CSV values written in — on the
	unified update lane, and the updated activities ride the stream frame.
	The layout is the settled variant C: a
	field-mapping card (identity fields inline with the heading, value fields
	in a chip grid) above a preview of activity cards, with a horizontal
	summary bar carrying the global Cancel and Commit.
-->

<script lang="ts">
  import { Fileupload, Select } from "flowbite-svelte";
  import { CloseOutline } from "flowbite-svelte-icons";
  import Modal from "../Widgets/Modal.svelte";
  import NeutralButton from "../Widgets/NeutralButton.svelte";
  import Chip from "../Widgets/Chip.svelte";
  import { activities, importValues } from "../lib/activity";
  import { stateValues } from "../lib/mapable.svelte";
  import { METRIC_LABEL, fmtMetric } from "../lib/metrics";
  import {
    FIELDS,
    IDENTITY_FIELDS,
    VALUE_FIELDS,
    NEAREST,
    parseCsv,
    parseNumber,
    defaultMapping,
    matchRows,
    nearest,
    resolvePicks,
    commitActivities,
    localMinute,
    type ImportField,
    type ImportRow,
    type ParsedCsv,
    type ValueField,
  } from "../lib/csvimport";
  import * as m from "../../paraglide/messages";

  interface Props {
    open: boolean;
  }

  let { open = $bindable() }: Props = $props();

  let files: FileList | undefined = $state();
  let parsed = $state<ParsedCsv | undefined>();
  /// The CSV column each activity field draws from — the single source of
  /// truth, seeded by auto-detection on load. A CSV column feeds at most
  /// one field.
  let sourceOf = $state<Partial<Record<ImportField, string | undefined>>>({});
  /// rowIndex → activity id: the rider's manual picks, always honoured.
  let manualPicks = $state<Record<number, string>>({});
  /// The row indexes the rider dropped out of the import: a dropped row
  /// leaves the preview and the commit and releases its claim on its
  /// activity — unlike a skip, which keeps the row visible with its values
  /// out of the commit.
  let dropped = $state<Record<number, boolean>>({});

  /// Parse the picked file in-browser — no server round-trip.
  async function onFile() {
    const file = files && files[0];
    if (!file) return;
    parsed = parseCsv(await file.text());
    const mapping = defaultMapping(parsed.headers);
    sourceOf = Object.fromEntries(
      FIELDS.map((f) => [f, parsed!.headers.find((h) => mapping[h] === f)]),
    );
    manualPicks = {};
    dropped = {};
  }

  /// The header → field mapping `matchRows` expects, inverted from
  /// `sourceOf`.
  let mapping = $derived.by(() => {
    const map: Record<string, ImportField | undefined> = {};
    for (const f of FIELDS) {
      const src = sourceOf[f];
      if (src) map[src] = f;
    }
    return map;
  });

  let matched = $derived(
    parsed ? matchRows(parsed, mapping, stateValues(activities)) : [],
  );
  /// The rows in the import: the matched rows minus the dropped ones — the
  /// summary bar counts these, so a dropped row leaves the counts too. The
  /// de-duplication runs on these, so dropping the first row of a duplicate
  /// pair lets the second claim the activity.
  let rows = $derived(matched.filter((x) => !dropped[x.index]));
  /// First-come-first-served de-duplication in one ordered pass.
  let resolved = $derived(resolvePicks(rows, manualPicks));
  let accepted = $derived(rows.filter((r) => resolved.picks[r.index] !== ""));
  let skipped = $derived(rows.length - accepted.length);

  /// The CSV columns field `f` may draw from: every header not already
  /// drawn by another field, so a CSV column feeds at most one field.
  function sourceOptions(f: ImportField) {
    const taken = new Set(
      FIELDS.filter((g) => g !== f)
        .map((g) => sourceOf[g])
        .filter((s): s is string => !!s),
    );
    return [
      { value: "", name: m.filter_none_option() },
      ...(parsed?.headers ?? [])
        .filter((h) => !taken.has(h))
        .map((h) => ({ value: h, name: h })),
    ];
  }

  const FIELD_LABEL: Record<ImportField, () => string> = {
    start: m.import_field_start,
    title: m.import_field_title,
    climb: m.act_field_climb,
    descend: m.act_field_descend,
    distance: m.act_field_distance,
    time: m.act_field_time,
    duration: m.act_field_duration,
    energy: m.import_field_energy,
  };

  /// The chip value for a skipped row's field — the row is out of the
  /// import, its card keeps the row's CSV values: the cell parsed with the
  /// backend's number rule and formatted through the shared metric
  /// formatter — the one the activity cards use. A field with no CSV column
  /// — or a cell that is not a number — shows the raw cell or "-", flagged
  /// rather than crashing the import.
  function chipValue(row: ImportRow, f: ValueField): string {
    const src = sourceOf[f];
    if (!src || !parsed) return "-";
    const raw = row.cells[parsed.headers.indexOf(src)] ?? "";
    const n = parseNumber(raw);
    if (n === undefined) return raw || "-";
    return fmtMetric(f, n);
  }

  /// The stored activity a row's pick resolved to — `undefined` for a
  /// skipped row: the row is out of the import, there is no post-import
  /// activity to show.
  function storedOf(row: ImportRow) {
    const id = resolved.picks[row.index];
    return id ? activities[id] : undefined;
  }

  /// The post-import value of an importing row's field: the mapped CSV cell
  /// when it parses — the client-side merge the commit carries — else the
  /// stored value.
  function postImport(row: ImportRow, f: ValueField): number | undefined {
    const src = sourceOf[f];
    if (src && parsed) {
      const n = parseNumber(row.cells[parsed.headers.indexOf(src)] ?? "");
      if (n !== undefined) return n;
    }
    return storedOf(row)?.[f];
  }

  /// The chip value for an importing row's field: the full post-import
  /// activity's value, formatted through the shared metric formatter; "-"
  /// when the activity carries no value for the field.
  function chipText(row: ImportRow, f: ValueField): string {
    const n = postImport(row, f);
    return n === undefined ? "-" : fmtMetric(f, n);
  }

  /// The old-value badge for an importing row's field: `undefined` when the
  /// field is unchanged — the post-import value equals the stored one,
  /// including every field the import never touches — else the stored value
  /// formatted, "-" when the stored activity carried none.
  function changedText(row: ImportRow, f: ValueField): string | undefined {
    const stored = storedOf(row)?.[f];
    const post = postImport(row, f);
    if (post === stored) return undefined;
    return stored === undefined ? "-" : fmtMetric(f, stored);
  }

  /// The picker items for a row: skip plus the nearest activities, in
  /// `date — title` order — date-first, matching the card header. An
  /// activity another row has claimed is disabled: each activity is
  /// selectable only once.
  function pickOptions(row: ImportRow) {
    return [
      { value: "", name: m.import_skip() },
      ...nearest(row.minute, stateValues(activities), NEAREST).map((a) => ({
        value: a.id,
        name: `${localMinute(a)} — ${a.name}`,
        disabled:
          a.id in resolved.claimedBy && resolved.claimedBy[a.id] !== row.index,
      })),
    ];
  }

  /// Global cancel: discard the whole import and close.
  function cancel() {
    files = undefined;
    parsed = undefined;
    sourceOf = {};
    manualPicks = {};
    dropped = {};
    open = false;
  }

  async function commit() {
    try {
      await importValues(
        commitActivities(
          rows,
          resolved.picks,
          parsed!,
          sourceOf,
          stateValues(activities),
        ),
      );
      // The 204 carries no body: the updated activities ride the stream
      // frame — nothing is merged here.
      cancel();
    } catch {
      // The toast is already raised by the seam; the import stays open so
      // the rider can retry.
    }
  }
</script>

<Modal bind:open title={m.import_title()}>
  {#if !parsed}
    <Fileupload
      bind:files
      accept="text/csv"
      title={m.import_hint()}
      onchange={onFile}
    />
  {:else if matched.length === 0}
    {m.import_no_rows()}
  {:else}
    <!-- Horizontal summary bar -->
    <div
      class="tb-surface-secondary rounded-lg border p-3 mb-4 flex flex-wrap items-center gap-x-6 gap-y-2 text-sm"
    >
      <span>
        <b class="tb-text-strong">{rows.length}</b>
        <span class="tb-text-muted"> {m.import_parsed()}</span>
      </span>
      <span class="text-green-600 dark:text-green-400">
        <b>{accepted.length}</b>
        {m.import_will_import()}
      </span>
      <span class="tb-text-muted">
        <b>{skipped}</b>
        {m.import_skipped()}
      </span>
    </div>

    <!-- Field mapping: the identity fields (start, title) lead the card on
         their own row, mirroring the activity card's header; the value
         fields sit in the chip grid below. -->
    <div class="tb-surface-secondary rounded-lg border p-3 mb-4">
      <div class="flex items-center justify-between gap-2 mb-1 sm:mb-2">
        <div class="tb-text-muted text-xs">
          {m.import_mapping()}
        </div>
        <div class="grid grid-cols-2 gap-1 sm:gap-2 w-1/2 shrink-0">
          {#each IDENTITY_FIELDS as f (f)}
            <div>
              <div class="tb-text-muted text-xs mb-0.5">
                {FIELD_LABEL[f]()}
              </div>
              <Select
                size="sm"
                placeholder=""
                items={sourceOptions(f)}
                value={sourceOf[f] ?? ""}
                onchange={(e) =>
                  (sourceOf[f] =
                    (e.currentTarget as HTMLSelectElement).value || undefined)}
              />
            </div>
          {/each}
        </div>
      </div>
      <div class="grid grid-cols-3 sm:grid-cols-6 gap-1 sm:gap-2">
        {#each VALUE_FIELDS as f (f)}
          <div>
            <div class="tb-text-muted text-xs mb-0.5">
              {FIELD_LABEL[f]()}
            </div>
            <Select
              size="sm"
              placeholder=""
              items={sourceOptions(f)}
              value={sourceOf[f] ?? ""}
              onchange={(e) =>
                (sourceOf[f] =
                  (e.currentTarget as HTMLSelectElement).value || undefined)}
            />
          </div>
        {/each}
      </div>
    </div>

    <!-- One card per CSV row: the row's identity (start — title) and its
         match select in the header, the full post-import activity as
         ActCard-style metric chips below (a skipped row keeps its CSV
         values). -->
    {#if rows.length === 0}
      <p class="tb-text-muted text-sm">{m.import_all_dropped()}</p>
    {:else}
      <div class="flex flex-col gap-3">
        {#each rows as row (row.index)}
          <div class="tb-surface-primary rounded-lg border p-3">
            <div class="flex flex-wrap items-center justify-between gap-2 mb-3">
              <div class="min-w-0 tb-text-heading">
                <span class="text-sm">{row.start}</span>
                <span> — </span>
                <span class="text-sm font-bold wrap-break-word">
                  {row.title}
                </span>
              </div>
              <div class="flex items-center gap-2 shrink-0 w-64">
                <Select
                  size="sm"
                  placeholder=""
                  items={pickOptions(row)}
                  value={resolved.picks[row.index]}
                  onchange={(e) =>
                    (manualPicks[row.index] = (
                      e.currentTarget as HTMLSelectElement
                    ).value)}
                />
                <!-- Drop the row out of the import: it leaves the preview
                     and the commit, and releases its claim on its activity.
                     type="button": the modal's form would submit otherwise. -->
                <button
                  type="button"
                  class="text-tb-400 hover:text-red-500 dark:hover:text-red-400 shrink-0"
                  onclick={() => (dropped[row.index] = true)}
                  aria-label={m.import_drop_row({ title: row.title })}
                >
                  <CloseOutline class="h-4 w-4" />
                </button>
              </div>
            </div>
            <div class="grid grid-cols-3 sm:grid-cols-6 gap-1 sm:gap-2">
              {#each VALUE_FIELDS as f (f)}
                {#if resolved.picks[row.index]}
                  <!-- An importing row: the full post-import activity —
                       every field with its post-import value; a field that
                       differs from the stored one carries the accent tint
                       plus the old-value badge (US 19 amended, US 36). -->
                  <Chip
                    value={chipText(row, f)}
                    label={METRIC_LABEL[f]}
                    changed={changedText(row, f)}
                  />
                {:else}
                  <!-- A skipped row: out of the import, its card keeps the
                       row's CSV values. -->
                  <Chip value={chipValue(row, f)} label={METRIC_LABEL[f]} />
                {/if}
              {/each}
            </div>
          </div>
        {/each}
      </div>
    {/if}
  {/if}
  {#snippet footer()}
    <div class="flex justify-end w-full gap-2">
      {#if parsed && rows.length > 0}
        <NeutralButton
          onclick={commit}
          class="border"
          disabled={accepted.length === 0}
        >
          {m.import_commit({ count: accepted.length })}
        </NeutralButton>
      {/if}
      <NeutralButton onclick={cancel}>{m.action_cancel()}</NeutralButton>
    </div>
  {/snippet}
</Modal>
