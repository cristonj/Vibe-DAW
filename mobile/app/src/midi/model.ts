import { musicalPosition, meterAt } from "../motion.ts";
import type { MidiEdit, Song } from "../state";

export type Tone = MidiEdit["notes"][number];
export const clamp = (v: number, min: number, max: number) =>
  Math.max(min, Math.min(max, v));
export const pitchName = (p: number) =>
  "C C♯ D D♯ E F F♯ G G♯ A A♯ B".split(" ")[p % 12] + (Math.floor(p / 12) - 1);

export function initial(
  song: Song,
  track: number | null,
  clip: number | null,
): MidiEdit {
  const t = track === null ? undefined : song.tracks[track],
    source = clip === null ? undefined : t?.clips[clip];
  const beat = (t: number) => musicalPosition(song, t).beat;
  const span = (start: number, end: number) => beat(end) - beat(start);
  const label = (t?.sound ?? t?.name + " " + t?.kind).toLowerCase();
  const sound = /drum|kit|perc|kick|snare|hi-hat/.test(label)
    ? "drums"
    : /bass/.test(label)
      ? "bass"
      : /string|violin|cello/.test(label)
        ? "strings"
        : "keys";
  const end =
    t?.clips.reduce(
      (v, x) =>
        Math.max(
          v,
          (x.startBeat ?? beat(x.start)) + (x.beats ?? span(x.start, x.end)),
        ),
      0,
    ) ?? 0;
  const m = meterAt(song, "start", end);
  const length = (4 * m.numerator) / m.denominator;
  const next = m.start + Math.ceil((end - m.start) / length - 1e-7) * length;
  const start = source ? (source.startBeat ?? beat(source.start)) : next;
  const meter = meterAt(song, "start", start);
  return {
    kind: "midi",
    track,
    clip,
    sound,
    name: source?.name ?? (t?.name || "Keys"),
    startBeat: start,
    beats: source
      ? (source.beats ?? span(source.start, source.end))
      : (4 * meter.numerator) / meter.denominator,
    notes:
      source?.notes?.map((n, index) => ({
        index,
        pitch: n.pitch,
        velocity: n.velocity,
        start: n.beat ?? span(source.start, n.start),
        duration: n.duration ?? span(n.start, n.end),
      })) ?? [],
  };
}
export function repeat(edit: MidiEdit) {
  return {
    ...edit,
    beats: edit.beats * 2,
    notes: [
      ...edit.notes,
      ...edit.notes.map(({ pitch, start, duration, velocity }) => ({
        pitch,
        start: start + edit.beats,
        duration,
        velocity,
      })),
    ],
  };
}
export function quantize(edit: MidiEdit, step: number) {
  return {
    ...edit,
    notes: edit.notes.map((n) => ({
      ...n,
      start: clamp(
        Math.round(n.start / step) * step,
        0,
        edit.beats - n.duration,
      ),
    })),
  };
}

// Render one short mono PCM buffer so chords share a sample clock on mobile.
export function wav(
  notes: (Tone & { sound?: MidiEdit["sound"] })[],
  voice: MidiEdit["sound"],
  bpm: number,
  beats: number,
  limit = 30,
) {
  const rate = 24000,
    perBeat = 60 / bpm,
    frames = Math.ceil(Math.min(limit, beats * perBeat) * rate);
  const samples = new Float32Array(frames);
  for (const n of notes) {
    const sound = n.sound ?? voice;
    const offset = Math.round(n.start * perBeat * rate),
      count = Math.min(frames - offset, Math.ceil(n.duration * perBeat * rate));
    const freq = 440 * 2 ** ((n.pitch - 69) / 12);
    for (let j = Math.max(0, -offset); j < count; j++) {
      const t = j / rate,
        phase = t * freq * 2 * Math.PI;
      const wave =
        sound === "drums"
          ? (n.pitch <= 36
              ? Math.sin(300 * t + 18 * (1 - Math.exp(-55 * t)))
              : Math.random() * 2 - 1) *
            Math.exp(-t * (n.pitch >= 42 ? 35 : 13))
          : sound === "bass"
            ? Math.tanh(1.7 * Math.sin(phase))
            : sound === "strings"
              ? (Math.sin(phase) +
                  0.45 * Math.sin(phase * 1.006) +
                  0.25 * Math.sin(phase * 2)) *
                Math.min(1, t * 14)
              : (Math.sin(phase) +
                  0.32 * Math.sin(phase * 2) +
                  0.12 * Math.sin(phase * 3)) *
                Math.exp(-2 * t);
      samples[offset + j] +=
        wave * n.velocity * Math.min(1, j / 90, (count - j) / 360);
    }
  }
  const bytes = new Uint8Array(44 + 2 * frames),
    view = new DataView(bytes.buffer);
  const word = (i: number, v: number) => view.setUint32(i, v, true);
  word(0, 0x46464952);
  word(4, bytes.length - 8);
  word(8, 0x45564157);
  word(12, 0x20746d66);
  word(16, 16);
  word(20, 0x10001);
  word(24, rate);
  word(28, 2 * rate);
  word(32, 0x100002);
  word(36, 0x61746164);
  word(40, frames * 2);
  samples.forEach((v, i) =>
    view.setInt16(44 + i * 2, Math.tanh(v * 0.42) * 30000, true),
  );
  return bytes;
}
