import type { Song } from "./state";
// Same clock integral, bar coordinates and easing as model/tempo.rs,
// model/meter.rs and skin/wordmark.rs.
export type Clock = Pick<Song, "tempo" | "meters" | "meter" | "bpm">;
function segment(song: Clock, unit: "second" | "beat", at: number) {
  const points = song.tempo;
  const i = points?.findLastIndex((t) => t[unit] <= at) ?? -1;
  const point = points?.[i] ?? { bpm: song.bpm, beat: 0, second: 0 };
  const next = points?.[i + 1];
  const slope =
    next?.ramp && next.beat > point.beat
      ? (next.bpm - point.bpm) / (next.beat - point.beat)
      : 0;
  return { point, slope };
}
export function beatTime(song: Clock, beat: number) {
  const { point, slope } = segment(song, "beat", beat);
  const delta = Math.max(0, beat - point.beat);
  return (
    point.second +
    (Math.abs(slope) < 1e-9
      ? (delta * 60) / point.bpm
      : (60 * Math.log1p((slope * delta) / point.bpm)) / slope)
  );
}
export function meterAt(song: Clock, unit: "start" | "bar", at: number) {
  return (
    song.meters?.findLast((m) => m[unit] <= at) ?? {
      bar: 1,
      start: 0,
      numerator: song.meter[0],
      denominator: song.meter[1],
    }
  );
}
export function barBeat(song: Clock, number: number) {
  const m = meterAt(song, "bar", number);
  return m.start + ((number - m.bar) * 4 * m.numerator) / m.denominator;
}
export function musicalPosition(song: Clock, second: number) {
  const { point, slope } = segment(song, "second", second);
  const elapsed = Math.max(0, second - point.second);
  const beat =
    point.beat +
    (Math.abs(slope) < 1e-9
      ? (elapsed * point.bpm) / 60
      : (point.bpm * Math.expm1((slope * elapsed) / 60)) / slope);
  const meter = meterAt(song, "start", beat);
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

// Sample only the next visible label, even for a long, zoomed-out arrangement.
export function timeline(song: Clock & Pick<Song, "duration">, width: number) {
  const length = Math.max(0.001, song.duration);
  const x = (time: number) => clamp(time / length) * width;
  const seconds = (px: number) => clamp(px / Math.max(1, width)) * length;
  const bars: { number: number; x: number }[] = [];
  for (let time = 0; time < length;) {
    const { bar, since } = musicalPosition(song, time);
    const number = bar + (since > 1e-7 ? 1 : 0);
    const start = beatTime(song, barBeat(song, number));
    if (!(start < length) || start < time - 1e-6) break;
    bars.push({ number, x: x(start) });
    time = start + (30 * length) / Math.max(1, width);
  }
  return { x, seconds, bars };
}
