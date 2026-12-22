/** Whether letting go of a dragged sheet closes it: far enough, or flicked. */
export const dismisses = (dy: number, velocity: number, height: number) =>
  dy > Math.min(120, height / 3) || (dy > 12 && velocity > 0.6);
/** A desktop too old for a request only says it is unsupported. */
export const friendly = (message: string) =>
  message.includes("Unsupported Connect operation")
    ? "Your computer is running an older version of Vibe. Quit and reopen Vibe there, install any update it offers, then try again."
    : message;
export type Span = { start: number; end: number; text: string };
export type Line = Span & {
  cueId?: string;
  singer?: string;
  words: (Span & {
    pitch?: number | null;
    joined?: boolean;
    stress?: boolean;
    say?: string;
  })[];
};
export type MidiEdit = {
  kind: "midi";
  track: number | null;
  clip: number | null;
  name: string;
  sound: "keys" | "bass" | "drums" | "strings";
  startBeat: number;
  beats: number;
  notes: {
    pitch: number;
    start: number;
    duration: number;
    velocity: number;
    index?: number;
  }[];
};
export type MixEdit = {
  kind: "mix";
  track: number;
  volumeDb: number;
  pan: number;
  muted: boolean;
  solo: boolean;
};
export type SongEdit = MidiEdit | MixEdit | { kind: "lyrics"; lines: Line[] };
export function position(lines: Line[], time: number) {
  const active = (s: Span) => time >= s.start && time < s.end;
  const line = lines.findIndex(active);
  return { line, word: lines[line]?.words.findIndex(active) ?? -1 };
}
export type Note = {
  beat?: number;
  duration?: number;
  pitch: number;
  start: number;
  end: number;
  velocity: number;
};
export type Clip = {
  color?: string;
  name: string;
  start: number;
  end: number;
  notes?: Note[];
  startBeat?: number;
  beats?: number;
  peaks?: number[];
};
export type Track = {
  sound?: string;
  name: string;
  color: string;
  kind: string;
  muted: boolean;
  solo: boolean;
  volumeDb: number;
  pan: number;
  clips: Clip[];
};
export type Part =
  | ({ kind: "track"; track: number } & Pick<Track, "name" | "color" | "clips">)
  | { kind: "edit"; track: number; from: number; to: number; summary: string }
  | { kind: "audio"; track: number | null; from: number; to: number }
  | {
      kind: "notes";
      track: number;
      from: number;
      to: number;
      notes: Note[];
      bpm: number;
    }
  | {
      kind: "chart";
      title: string;
      unit?: string;
      style: "line" | "bars";
      labels: string[];
      values: number[];
      before?: number[] | null;
    };
export function timeline(
  duration: number,
  width: number,
  bpm: number,
  [n, d]: number[],
) {
  const length = Math.max(0.001, duration);
  const bar = ((60 / Math.max(1, bpm)) * n * 4) / d;
  const x = (time: number) => Math.max(0, Math.min(1, time / length)) * width;
  const seconds = (px: number) =>
    Math.max(0, Math.min(1, px / Math.max(1, width))) * length;
  const stride = Math.max(1, Math.ceil(30 / Math.max(0.001, x(bar))));
  const bars = Array.from(
    { length: Math.ceil(length / bar / stride) },
    (_, i) => ({ number: i * stride + 1, x: x(i * stride * bar) }),
  );
  const location = (time: number) =>
    1 + Math.floor(time / bar) + "." + (1 + (Math.floor((time / bar) * n) % n));
  return { x, seconds, bars, location, bar };
}
export type Turn = {
  question: string;
  answer: string;
  parts?: Part[];
  workedSecs: number;
  steps: string[];
  checks: string[];
};
export type Thread = {
  thread: string;
  title: string;

  busy: boolean;
  startedAt?: number | null;
  updatedAt?: number;
  error: string | null;
  queue: string[];
  /** Set when recent chat needs a yes before `to` receives it. */
  sharing?: null | { from: string | null; to: string };
  live: null | { steps: string[]; text: string };
  turns: Turn[];
};
export function poll(state: Pick<Thread, "busy"> | undefined, active: boolean) {
  return !active ? 0 : state?.busy ? 1000 : 4000;
}
export type Item = {
  id: string;
  name: string;
  bpm: number;
  updatedAt: number;
  revision: string;
};
export type Song = Item & {
  tempo?: { second: number; beat: number; bpm: number; ramp?: boolean }[];
  meters?: {
    bar: number;
    start: number;
    numerator: number;
    denominator: number;
  }[];
  key: string;
  duration: number;
  lyrics: Line[];
  sections: { start: number; text: string }[];
  tracks: Track[];
  meter: [number, number];
  truncated?: boolean;
};
export type Row = Pick<Thread, "title" | "thread" | "busy"> & {
  unread: boolean;
  updatedAt?: number;
  preview: string;
};
/** Relative time as T3 Code writes it: now, 5m, 2h, 3d. */
export function ago(stamp: number, now = Date.now()) {
  const m = Math.floor((now - stamp) / 60000);
  return m < 1
    ? "now"
    : m < 60
      ? m + "m"
      : m < 1440
        ? Math.floor(m / 60) + "h"
        : Math.floor(m / 1440) + "d";
}
