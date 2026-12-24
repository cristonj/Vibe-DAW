import { beatTime, musicalPosition, type Clock } from "./motion.ts";
import type { Song } from "./state";

/** What the phone remembers about a recording, saved beside it. */
export type Take = {
  /** When it was recorded. Also its file name. */
  id: number;
  song: string;
  name: string;
  /** Seconds into the song at the first sample. Below zero when recording ran
   * before bar 1. Phone and headphone delay is not measured. */
  start?: number;
  /** The same place in beats, which holds when the tempo changes later. */
  beat?: number;
  /** How long it runs. */
  seconds?: number;
  /** The track it was sent to, so it isn't sent twice by accident. */
  sent?: string;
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
    beat: number(saved.beat),
    seconds: number(saved.seconds),
    sent: typeof saved.sent === "string" ? saved.sent : undefined,
    revision: typeof saved.revision === "string" ? saved.revision : undefined,
    keep: saved.keep === true,
  };
}
export const writeTake = (take: Take) => JSON.stringify(take);
export const takeName = (take: Take) =>
  take.name || new Date(take.id).toLocaleString();
export function takePlace(take: Take, song: Clock) {
  const beat = takeBeat(take, song);
  if (beat === undefined) return "No position";
  return "Starts at bar " + place(song, beat);
}
/** A beat as people count it: bar 5, beat 3 is "5.3". */
export function place(song: Clock, beat: number) {
  // Just over the line, so rounding never says the beat before.
  const at = beatTime(song, Math.max(0, beat)) + 1e-6;
  const { bar, unit } = musicalPosition(song, at);
  return bar + "." + unit;
}
/** Seconds as beats, also before bar 1 where the first tempo carries on. */
export const beatAt = (song: Clock, seconds: number) =>
  seconds < 0
    ? (seconds * musicalPosition(song, 0).bpm) / 60
    : musicalPosition(song, seconds).beat;
/** Where a take goes in the song. `early` pulls it forward, in milliseconds,
 * to make up for the delay of headphones and the microphone. */
export function takeBeat(take: Take, song: Clock, early = 0) {
  const beat =
    take.beat ??
    (take.start === undefined ? undefined : beatAt(song, take.start));
  if (beat === undefined || !early) return beat;
  const seconds =
    beat < 0
      ? (beat * 60) / musicalPosition(song, 0).bpm
      : beatTime(song, beat);
  return beatAt(song, seconds - early / 1000);
}
/** What a take is called in the song. A date makes a poor track name. */
export function songName(take: Take, tracks: { name: string }[]) {
  const base = take.name || "Take";
  const used = new Set(tracks.map((t) => t.name));
  if (!used.has(base) && take.name) return base;
  let n = take.name ? 2 : 1;
  while (used.has(base + " " + n)) n++;
  return base + " " + n;
}
/** Audio tracks a take fits on, by index. The computer checks again. */
export function openTracks(
  song: Pick<Song, "tracks"> & Clock,
  beat: number,
  seconds: number,
) {
  const from = beatTime(song, Math.max(0, beat)),
    to = from + seconds;
  return song.tracks.flatMap((t, i) =>
    t.kind === "audio" &&
    t.clips.every((clip) => clip.end <= from + 1e-3 || clip.start >= to - 1e-3)
      ? [i]
      : [],
  );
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
