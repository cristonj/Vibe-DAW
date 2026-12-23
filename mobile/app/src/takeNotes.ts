import { musicalPosition, type Clock } from "./motion.ts";

/** What the phone remembers about a recording, saved beside it. */
export type Take = {
  /** When it was recorded. Also its file name. */
  id: number;
  song: string;
  name: string;
  /** Seconds into the song at the first sample. Below zero when recording ran
   * before bar 1. Phone and headphone delay is not measured. */
  start?: number;
  /** The song as it was, since tempo changes would move the place. */
  revision?: string;
  keep: boolean;
};
const number = (v: unknown) =>
  typeof v === "number" && Number.isFinite(v) ? v : undefined;

/** Takes from before positions were kept have no notes, and still list. */
export function readTake(song: string, id: number, text?: string): Take {
  let saved: Record<string, unknown> = {};
  try {
    saved = JSON.parse(text ?? "{}") ?? {};
  } catch {}
  return {
    id,
    song,
    name: typeof saved.name === "string" ? saved.name : "",
    start: number(saved.start),
    revision: typeof saved.revision === "string" ? saved.revision : undefined,
    keep: saved.keep === true,
  };
}
export const writeTake = (take: Take) => JSON.stringify(take);
export const takeName = (take: Take) =>
  take.name || new Date(take.id).toLocaleString();
export function takePlace(take: Take, song: Clock) {
  if (take.start === undefined) return "No position";
  const { bar, unit } = musicalPosition(song, Math.max(0, take.start));
  return "Starts at bar " + bar + "." + unit;
}

/** Works out where the first sample sits, from the song and recorder clocks.
 * Both report late while they start, so two readings have to agree. */
export function placeFinder(tolerance = 0.04) {
  let last: number | undefined, clock: number | undefined;
  return (songTime: number, recorded: number) => {
    const moving = clock !== undefined && songTime > clock;
    clock = songTime;
    if (!moving || recorded <= 0) return;
    const start = songTime - recorded;
    const steady = last !== undefined && Math.abs(start - last) <= tolerance;
    last = start;
    return steady ? start : undefined;
  };
}

/** One bar of clicks at the tempo and meter of the playhead. */
export function countIn(song: Clock, time: number) {
  const { bpm, meter } = musicalPosition(song, time);
  const beats = 4 / meter.denominator;
  return {
    clicks: meter.numerator,
    seconds: (beats * 60) / bpm,
    bpm,
    beats: meter.numerator * beats,
    notes: Array.from({ length: meter.numerator }, (_, i) => ({
      pitch: i ? 91 : 98,
      start: i * beats,
      duration: Math.min(0.12, beats),
      velocity: i ? 0.6 : 0.95,
    })),
  };
}
