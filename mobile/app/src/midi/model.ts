import { musicalPosition, meterAt } from "../motion.ts";
import type { MidiEdit, Song } from "../state";

export type Tone = MidiEdit["notes"][number];
export const clamp = (v: number, min: number, max: number) =>
  Math.max(min, Math.min(max, v));
const sharps = "C C♯ D D♯ E F F♯ G G♯ A A♯ B".split(" "),
  flats = "C D♭ D E♭ E F G♭ G A♭ A B♭ B".split(" ");
export const pitchName = (p: number, flat = false) =>
  (flat ? flats : sharps)[p % 12] + (Math.floor(p / 12) - 1);
export const isBlack = (p: number) => [1, 3, 6, 8, 10].includes(p % 12);

const modes: Record<string, number> = {
  "": 0,
  M: 0,
  maj: 0,
  major: 0,
  ionian: 0,
  lydian: 1,
  mixolydian: -1,
  dorian: -2,
  m: -3,
  min: -3,
  minor: -3,
  aeolian: -3,
  blues: -3,
  phrygian: -4,
  locrian: -5,
};
/** Whether a key is written with flats. Names Vibe can't read use sharps. */
export function flatKey(key: string) {
  const [, root, accidental, name] =
    /^\s*([A-Ga-g])([#♯b♭]?)\s*(.*?)\.?\s*$/.exec(key) ?? [];
  // "Harmonic minor" and "major pentatonic" are written like their parent.
  const mode =
    modes[name] ??
    modes[
      name
        ?.toLowerCase()
        .replace(/harmonic|melodic|natural|pentatonic/g, "")
        .trim()
    ];
  if (!root || mode === undefined) return false;
  // Steps along the circle of fifths from C major.
  const sharp = accidental ? (/[#♯]/.test(accidental) ? 7 : -7) : 0;
  return "FCGDAEB".indexOf(root.toUpperCase()) - 1 + sharp + mode < 0;
}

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

/** Names from the General MIDI kit, as the desktop writes them. */
const drums =
  "Kick 2,Kick,Rim,Snare,Clap,Snare 2,Floor tom,Hat,Floor tom 2,Pedal hat,Tom,Open hat,Perc,High tom,Crash,High tom 2,Ride,China,Ride bell,Tambourine,Splash,Cowbell,Crash 2,Vibraslap,Ride 2,High bongo,Low bongo,Muted conga,Open conga,Low conga,High timbale,Low timbale,High agogo,Low agogo,Cabasa,Shaker,Short whistle,Long whistle,Short guiro,Long guiro,Claves,High block,Low block,Muted cuica,Open cuica,Muted triangle,Open triangle".split(
    ",",
  );
export const drumName = (pitch: number): string | undefined =>
  drums[pitch - 35];

/** Notes picked in the piano roll, by their place in the list. */
export type Picks = readonly number[];
const each = (edit: MidiEdit, picks: Picks, change: (n: Tone) => Tone) => {
  const chosen = new Set(picks);
  return {
    ...edit,
    notes: edit.notes.map((n, i) => (chosen.has(i) ? change(n) : n)),
  };
};
/** Moves the picked notes together. The first one to reach an edge stops all
 * of them, so a chord keeps its shape. */
export function moveNotes(
  edit: MidiEdit,
  picks: Picks,
  beats: number,
  semitones: number,
) {
  const chosen = picks.map((i) => edit.notes[i]).filter(Boolean);
  if (!chosen.length) return edit;
  const by = clamp(
    beats,
    -Math.min(...chosen.map((n) => n.start)),
    Math.max(
      0,
      edit.beats - Math.max(...chosen.map((n) => n.start + n.duration)),
    ),
  );
  const up = clamp(
    semitones,
    -Math.min(...chosen.map((n) => n.pitch)),
    127 - Math.max(...chosen.map((n) => n.pitch)),
  );
  return each(edit, picks, (n) => ({
    ...n,
    start: n.start + by,
    pitch: n.pitch + up,
  }));
}
export function stretchNotes(
  edit: MidiEdit,
  picks: Picks,
  beats: number,
  step: number,
) {
  return each(edit, picks, (n) => ({
    ...n,
    duration: clamp(
      n.duration + beats,
      Math.min(step, n.duration),
      Math.max(n.duration, edit.beats - n.start),
    ),
  }));
}
export const loudness = (edit: MidiEdit, picks: Picks, velocity: number) =>
  each(edit, picks, (n) => ({ ...n, velocity }));
export function removeNotes(edit: MidiEdit, picks: Picks) {
  const chosen = new Set(picks);
  return { ...edit, notes: edit.notes.filter((_, i) => !chosen.has(i)) };
}
/** Repeats the picked notes right after themselves, on the grid. The copies
 * come back picked, so pressing again carries on. */
export function duplicateNotes(edit: MidiEdit, picks: Picks, step: number) {
  const chosen = picks.map((i) => edit.notes[i]).filter(Boolean);
  if (!chosen.length) return { edit, picks };
  const from = Math.min(...chosen.map((n) => n.start)),
    to = Math.max(...chosen.map((n) => n.start + n.duration));
  const length = Math.max(1, Math.ceil((to - from) / step - 1e-6)) * step;
  const copies = chosen
    .map(({ index, ...n }) => ({ ...n, start: n.start + length }))
    .filter((n) => n.start + n.duration <= edit.beats + 1e-6);
  const first = edit.notes.length;
  return {
    edit: { ...edit, notes: [...edit.notes, ...copies] },
    picks: copies.length ? copies.map((_, i) => first + i) : picks,
  };
}
/** Notes that a drawn box touches. */
export function boxed(
  notes: Tone[],
  box: { from: number; to: number; low: number; high: number },
) {
  return notes.flatMap((n, i) =>
    n.start < box.to &&
    n.start + n.duration > box.from &&
    n.pitch >= box.low &&
    n.pitch <= box.high
      ? [i]
      : [],
  );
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
