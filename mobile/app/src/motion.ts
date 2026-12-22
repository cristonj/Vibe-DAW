import type { Song } from "./state";
// Same clock integral, bar coordinates and easing as model/tempo.rs,
// model/meter.rs and skin/wordmark.rs.
export function musicalPosition(
  song: Pick<Song, "tempo" | "meters" | "meter" | "bpm">,
  second: number,
) {
  const points = song.tempo;
  const i = points?.findLastIndex((t) => t.second <= second) ?? -1;
  const point = points?.[i] ?? { bpm: song.bpm, beat: 0, second: 0 };
  const next = points?.[i + 1];
  const slope =
    next?.ramp && next.beat > point.beat
      ? (next.bpm - point.bpm) / (next.beat - point.beat)
      : 0;
  const elapsed = Math.max(0, second - point.second);
  const beat =
    point.beat +
    (Math.abs(slope) < 1e-9
      ? (elapsed * point.bpm) / 60
      : (point.bpm * Math.expm1((slope * elapsed) / 60)) / slope);
  const meter = song.meters?.findLast((m) => m.start <= beat) ?? {
    bar: 1,
    start: 0,
    numerator: song.meter[0],
    denominator: song.meter[1],
  };
  const length = (meter.numerator * 4) / meter.denominator;
  const bars = Math.floor((beat - meter.start) / length);
  const since = beat - meter.start - bars * length;
  return {
    beat,
    since,
    bar: meter.bar + bars,
    unit: 1 + Math.floor((since * meter.denominator) / 4),
    bpm: point.bpm + slope * (beat - point.beat),
    meter,
  };
}
const clamp = (n: number) => Math.max(0, Math.min(1, n));
export function downbeat(since: number, peak: number, index: number) {
  const t = clamp((since - index * 0.075) / 0.64);
  return 1.45 * clamp((peak - 0.025) * 1.8) * 16 * t * t * (1 - t) * (1 - t);
}
export function dotPulse(since: number, peak: number) {
  return 1 + 0.21 * (1 - (since % 1)) ** 4 * clamp(peak * 12);
}
