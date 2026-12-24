import type { RackEdit, RackRow } from "./state";
/** The steps someone wants on or off, before saving. */
export type RowEdit = { track: string; wants: Record<number, boolean> };
export type RackEdits = Readonly<Record<string, RowEdit>>;
export const rowKey = (row: Pick<RackRow, "track" | "pitch">) =>
  row.track + ":" + row.pitch;

const wantsFor = (edits: RackEdits, row: RackRow, track: string) => {
  const edit = edits[rowKey(row)];
  return edit?.track === track ? edit.wants : {};
};
export const stepOn = (
  edits: RackEdits,
  row: RackRow,
  track: string,
  step: number,
) => wantsFor(edits, row, track)[step] ?? row.hits[step];
export function toggleStep(
  edits: RackEdits,
  row: RackRow,
  track: string,
  step: number,
): RackEdits {
  return {
    ...edits,
    [rowKey(row)]: {
      track,
      wants: {
        ...wantsFor(edits, row, track),
        [step]: !stepOn(edits, row, track, step),
      },
    },
  };
}
/** What still differs from the song. A track that was renamed, moved or
 * removed since is left out, so a step never lands on another instrument. */
export function rackChanges(
  edits: RackEdits,
  rows: RackRow[],
  names: string[],
  bar: number,
): RackEdit[] {
  return rows.flatMap((row) => {
    const steps = row.hits.flatMap((hit, i) =>
      stepOn(edits, row, names[row.track], i) === hit ? [] : [i],
    );
    return steps.length
      ? [
          {
            kind: "rack" as const,
            bar,
            track: row.track,
            pitch: row.pitch,
            steps,
          },
        ]
      : [];
  });
}
/** The rows after a save, until the computer sends them again. */
export function applied(rows: RackRow[], edit: RackEdit): RackRow[] {
  return rows.map((row) =>
    rowKey(row) === rowKey(edit)
      ? {
          ...row,
          hits: row.hits.map((hit, i) => hit !== edit.steps.includes(i)),
        }
      : row,
  );
}

/** A bar as the computer sent it, and what someone changed in it. */
export type RackBar = {
  rows: RackRow[];
  edits: RackEdits;
  /** The song these rows came from. Steps toggle, so old rows would lie. */
  revision?: string;
};
export type RackBars = Readonly<Record<number, RackBar>>;

/** Everything unsaved, bar by bar. */
export const allChanges = (bars: RackBars, names: string[]) =>
  Object.entries(bars).flatMap(([bar, { rows, edits }]) =>
    rackChanges(edits, rows, names, Number(bar)),
  );
/** Makes one bar sound like another. Bars of different lengths share what fits. */
export function copyBar(from: RackBar, to: RackBar, names: string[]): RackBar {
  const edits: Record<string, RowEdit> = {};
  for (const row of to.rows) {
    const track = names[row.track],
      source = from.rows.find((r) => rowKey(r) === rowKey(row));
    edits[rowKey(row)] = {
      track,
      wants: Object.fromEntries(
        row.hits.map((_, i) => [
          i,
          source ? !!stepOn(from.edits, source, track, i) : false,
        ]),
      ),
    };
  }
  return { ...to, edits };
}
export const clearRow = (
  edits: RackEdits,
  row: RackRow,
  track: string,
): RackEdits => ({
  ...edits,
  [rowKey(row)]: {
    track,
    wants: Object.fromEntries(row.hits.map((_, i) => [i, false])),
  },
});
