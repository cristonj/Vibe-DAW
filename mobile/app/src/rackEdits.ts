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
