<!--
	PROTOTYPE — variant A: the modal wizard.

	Plan: three variants of the CSV import preview flow (column mapping for
	any updatable value, not just climb/descend), switchable via ?variant=,
	mounted on the existing /activities route. This is variant A: the flow
	stays in a modal, told as numbered steps — source, column mapping,
	row-by-row review. Throwaway; no commit (stubbed).
-->

<script lang="ts">
  import {
    Badge,
    Table,
    TableBody,
    TableBodyCell,
    TableBodyRow,
    TableHead,
    TableHeadCell,
  } from "flowbite-svelte";
  import Modal from "../../Widgets/Modal.svelte";
  import NeutralButton from "../../Widgets/NeutralButton.svelte";
  import {
    SAMPLE_CSV,
    FAKE_ACTIVITIES,
    FIELDS,
    FIELD_LABELS,
    parseCsv,
    defaultMapping,
    matchRows,
    parseNumber,
    type Field,
    type ImportRow,
    type ParsedCsv,
  } from "./data";

  let open = $state(true);
  /// 1 = source, 2 = columns, 3 = review, 4 = done (commit stub).
  let step = $state(1);
  let parsed = $state<ParsedCsv | undefined>();
  let mapping = $state<Record<string, Field | undefined>>({});
  let dropped = $state<Set<number>>(new Set());
  /// rowIndex -> activity id, for rows the user re-points.
  let picks = $state<Record<number, string>>({});

  let rows: ImportRow[] = $derived(parsed ? matchRows(parsed, mapping) : []);

  /// A row is committed when it isn't dropped and its match is resolved:
  /// matched rows as-is; unmatched/ambiguous need a pick; duplicates must
  /// be dropped by the user (one of them goes).
  function resolved(row: ImportRow): boolean {
    if (dropped.has(row.index)) return false;
    if (row.status === "matched") return true;
    if (row.status === "duplicate") return false;
    return picks[row.index] !== undefined;
  }

  const accepted = $derived(rows.filter(resolved));
  const canCommit = $derived(
    rows.length > 0 && rows.every((r) => dropped.has(r.index) || resolved(r)),
  );

  function loadSample() {
    parsed = parseCsv(SAMPLE_CSV);
    mapping = defaultMapping(parsed.headers);
    dropped = new Set();
    picks = {};
    step = 2;
  }

  function commit() {
    // PROTOTYPE stub — the real flow POSTs {activity_id, values}[] and the
    // domain applies them in one transaction.
    step = 4;
  }

  function statusBadge(row: ImportRow): {
    color: "green" | "red" | "yellow" | "blue";
    text: string;
  } {
    switch (row.status) {
      case "matched":
        return { color: "green", text: "matched" };
      case "unmatched":
        return { color: "red", text: "no match" };
      case "ambiguous":
        return { color: "yellow", text: "2 matches" };
      case "duplicate":
        return { color: "blue", text: "duplicate" };
    }
  }

  /// The mapped value columns for a row, as [field, value] pairs.
  function rowValues(row: ImportRow): [Field, number | undefined][] {
    if (!parsed) return [];
    return parsed.headers
      .map((h, i) => [mapping[h], row.cells[i]] as const)
      .filter(([f]) => f && f !== "start" && f !== "title")
      .map(([f, cell]) => [f as Field, parseNumber(cell)]);
  }
</script>

<Modal bind:open title="CSV import (prototype A — modal wizard)">
  {#if step === 1}
    <p class="mb-4">Pick a Garmin Connect CSV export — or load the sample.</p>
    <input type="file" accept="text/csv" class="block mb-4 text-sm" />
    <NeutralButton onclick={loadSample}>Load sample export</NeutralButton>
  {:else if step === 2}
    <p class="mb-4">
      Columns were auto-detected — override any mapping. Every updatable value
      is a target, not just climb/descend.
    </p>
    <Table>
      <TableHead>
        <TableHeadCell>CSV column</TableHeadCell>
        <TableHeadCell>Mapped to</TableHeadCell>
      </TableHead>
      <TableBody>
        {#each parsed?.headers ?? [] as h}
          <TableBodyRow>
            <TableBodyCell class="font-medium">{h}</TableBodyCell>
            <TableBodyCell>
              <select
                class="bg-transparent border tb-border rounded-lg text-sm p-1"
                value={mapping[h] ?? ""}
                onchange={(e) =>
                  (mapping[h] =
                    (e.currentTarget as HTMLSelectElement).value === ""
                      ? undefined
                      : ((e.currentTarget as HTMLSelectElement)
                          .value as Field))}
              >
                <option value="">— ignore —</option>
                {#each FIELDS as f}
                  <option value={f}>{FIELD_LABELS[f]}</option>
                {/each}
              </select>
            </TableBodyCell>
          </TableBodyRow>
        {/each}
      </TableBody>
    </Table>
    <div class="flex justify-end gap-2 mt-4">
      <NeutralButton onclick={() => (step = 1)}>Back</NeutralButton>
      <NeutralButton onclick={() => (step = 3)}>Match rows</NeutralButton>
    </div>
  {:else if step === 3}
    <p class="mb-4">
      {accepted.length} of {rows.length} rows will be imported. Resolve the flagged
      rows, then commit.
    </p>
    <div class="overflow-x-auto">
      <Table>
        <TableHead>
          <TableHeadCell>Status</TableHeadCell>
          <TableHeadCell>Row</TableHeadCell>
          <TableHeadCell>Values</TableHeadCell>
          <TableHeadCell>Resolve</TableHeadCell>
        </TableHead>
        <TableBody>
          {#each rows as row}
            <TableBodyRow class={dropped.has(row.index) ? "opacity-40" : ""}>
              <TableBodyCell>
                <Badge color={statusBadge(row).color}>
                  {statusBadge(row).text}
                </Badge>
              </TableBodyCell>
              <TableBodyCell>
                <div class="font-medium">{row.title}</div>
                <div class="tb-text-faint text-xs">{row.minute}</div>
              </TableBodyCell>
              <TableBodyCell>
                <div class="flex flex-wrap gap-1">
                  {#each rowValues(row) as [f, v]}
                    <span
                      class="tb-fill rounded px-2 py-0.5 text-xs whitespace-nowrap"
                    >
                      {FIELD_LABELS[f]}: {v ?? "—"}
                    </span>
                  {/each}
                </div>
              </TableBodyCell>
              <TableBodyCell>
                {#if row.status === "matched"}
                  <span class="tb-text-faint text-xs">
                    {row.candidates[0]?.name}
                  </span>
                {:else if row.status === "duplicate"}
                  <NeutralButton
                    size="sm"
                    onclick={() => (
                      dropped.has(row.index)
                        ? dropped.delete(row.index)
                        : dropped.add(row.index),
                      (dropped = new Set(dropped))
                    )}
                  >
                    {dropped.has(row.index) ? "Keep" : "Drop"}
                  </NeutralButton>
                {:else}
                  <select
                    class="bg-transparent border tb-border rounded-lg text-sm p-1"
                    value={picks[row.index] ?? ""}
                    onchange={(e) =>
                      (picks[row.index] = (
                        e.currentTarget as HTMLSelectElement
                      ).value)}
                  >
                    <option value="">pick an activity…</option>
                    {#each FAKE_ACTIVITIES as a}
                      <option value={a.id}>{a.name} · {a.localMinute}</option>
                    {/each}
                  </select>
                {/if}
              </TableBodyCell>
            </TableBodyRow>
          {/each}
        </TableBody>
      </Table>
    </div>
    <div class="flex justify-end gap-2 mt-4">
      <NeutralButton onclick={() => (step = 2)}>Back</NeutralButton>
      <NeutralButton disabled={!canCommit} onclick={commit}>
        Commit {accepted.length} rows
      </NeutralButton>
    </div>
  {:else}
    <p>
      Committed {accepted.length} rows (prototype stub — nothing was sent). The real
      flow answers 204 and the updated activities ride the stream frame.
    </p>
    <div class="flex justify-end mt-4">
      <NeutralButton onclick={() => (open = false)}>Done</NeutralButton>
    </div>
  {/if}
</Modal>
