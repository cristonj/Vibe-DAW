import { barBeat, beatTime, musicalPosition, type Clock } from "./motion.ts";
import type { Song } from "./state";

/** Bars that repeat, first to last. No range means the whole song. */
export type Loop = { first: number; last: number; name?: string };

const start = (song: Clock, bar: number) => beatTime(song, barBeat(song, bar));
export const lastBar = (song: Clock & Pick<Song, "duration">) =>
  Math.max(1, musicalPosition(song, Math.max(0, song.duration - 1e-3)).bar);
/** The range in seconds, or nothing when the song no longer reaches it. */
export function loopSpan(song: Clock & Pick<Song, "duration">, loop: Loop) {
  const from = start(song, loop.first),
    to = Math.min(song.duration, start(song, loop.last + 1));
  return to - from > 0.05 ? { from, to } : undefined;
}
/** Every section as bars. One that starts inside a bar takes the whole bar. */
export function sectionLoops(
  song: Clock & Pick<Song, "duration" | "sections">,
): Loop[] {
  const end = lastBar(song);
  return song.sections.map((section, i) => {
    const next = song.sections[i + 1];
    const first = musicalPosition(song, section.start + 1e-3).bar;
    const last = next ? musicalPosition(song, next.start - 1e-3).bar : end;
    return { first, last: Math.max(first, last), name: section.text };
  });
}
export const barsLabel = (loop: Loop) =>
  loop.first === loop.last
    ? "Bar " + loop.first
    : "Bars " + loop.first + "–" + loop.last;
/** What the player does now: nothing, wait a moment, or go back. */
export function loopStep(time: number, span: { from: number; to: number }) {
  const left = span.to - time;
  if (left <= 0.004) return { back: true };
  return left < 0.15 ? { wait: left * 1000 } : {};
}
