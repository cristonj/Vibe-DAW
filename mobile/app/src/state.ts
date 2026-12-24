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
export type Effect = { name: string; amount?: number; bypass?: boolean };
export type InsertEdit = {
  kind: "insert";
  track: number;
  slot: number;
  amount: number;
};
export type RackRow = {
  track: number;
  pitch: number;
  name: string;
  hits: boolean[];
};
export type RackEdit = {
  kind: "rack";
  bar: number;
  track: number;
  pitch: number;
  steps: number[];
};
/** A recording from this phone, for the computer to put in the song. */
export type TakeEdit = {
  kind: "take";
  name: string;
  audio: string;
  /** Below zero when recording ran before bar 1. */
  startBeat: number;
  /** An audio track with room there, or a new one. */
  track: number | null;
};
export type SongEdit =
  | { kind: "all"; edits: SongEdit[] }
  | { kind: "rename"; name: string }
  | { kind: "master"; volumeDb: number }
  | { kind: "undo" | "redo" }
  | TakeEdit
  | RackEdit
  | InsertEdit
  | { kind: "heard"; job: string }
  | MidiEdit
  | MixEdit
  | { kind: "lyrics"; lines: Line[] };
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
  effects?: Effect[];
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
// Hosts send track, notes and audition cards alongside each edit.
// Explicit mentions and standalone charts remain useful outside that group.
export function changeDetails(parts: Part[], expanded: boolean) {
  const edited = new Set(
    parts.flatMap((p) => (p.kind === "edit" ? [p.track] : [])),
  );
  return {
    count: edited.size,
    visible:
      expanded || !edited.size
        ? parts
        : parts.filter(
            (p) =>
              p.kind === "chart" || p.track === null || !edited.has(p.track),
          ),
  };
}
export type Turn = {
  attachments?: string[];
  question: string;
  answer: string;
  parts?: Part[];
  origin?: string;
  summary?: string | null;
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
  /** Producer waits for this answer before it goes on. */
  question?: null | { question: string; options: string[] };
  /** The checklist Producer keeps while it works. */
  plan?: null | { step: string; status: "todo" | "doing" | "done" }[];
  live: null | {
    steps: string[];
    text: string;
    question?: string;
    attachments?: string[];
  };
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
  /** Hosts without a phone master level leave this out. */
  masterDb?: number;
  /** What Undo and Redo would change, or null when there is nothing. */
  undo?: string | null;
  redo?: string | null;
};
export type Row = Pick<Thread, "title" | "thread" | "busy"> & {
  archived?: boolean;
  pinned?: boolean;
  unread: boolean;
  /** Waits for an answer. */
  pending?: boolean;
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

// Quantize scrolling to half screens so lanes keep their identity between windows.
export function visibleRange(offset: number, extent: number) {
  const step = Math.max(1, extent / 2);
  const start = Math.floor(offset / step) * step;
  return [Math.max(0, start - step), start + extent + step * 2] as const;
}

export function library(items: Item[], query: string, byName: boolean) {
  const term = query.trim().toLowerCase();
  return items
    .filter((item) => item.name.toLowerCase().includes(term))
    .sort(
      (a, b) =>
        (byName ? 0 : b.updatedAt - a.updatedAt) ||
        a.name.localeCompare(b.name) ||
        a.id.localeCompare(b.id),
    );
}

export function threadResults(rows: Row[], query: string) {
  const term = query.trim().toLowerCase();
  return rows
    .filter(
      (row) =>
        !term ||
        [row.title, row.preview].some((text) =>
          text?.toLowerCase().includes(term),
        ),
    )
    .sort(
      (a, b) =>
        Number(!!a.archived) - Number(!!b.archived) ||
        Number(!!b.pinned) - Number(!!a.pinned) ||
        (b.updatedAt ?? 0) - (a.updatedAt ?? 0),
    );
}

export function changeSummary(summary: string) {
  return summary
    .split(" · ")
    .map((part) => {
      const match = /^(Tracks|Clips|Notes|Cues) (?:0 → )?(\d+)$/.exec(part);
      if (!match) return part.replace(/^Changed (?=\d)/, "");
      const noun = match[1].toLowerCase();
      return (
        match[2] +
        (part.includes("→") ? " new " : " ") +
        (match[2] === "1" ? noun.slice(0, -1) : noun)
      );
    })
    .join(" · ");
}

export function refreshedSong(
  cached: Song | undefined,
  reply: { song?: Song; unchanged?: boolean },
) {
  if (
    cached &&
    (reply.unchanged ||
      (cached.id === reply.song?.id &&
        cached.revision === reply.song.revision &&
        !!cached.tracks?.[0]?.effects === !!reply.song.tracks?.[0]?.effects))
  )
    return cached;
  if (!reply.song) throw Error("The computer returned no arrangement.");
  return reply.song;
}

export function clipChanged(
  original: Song,
  current: Song,
  track: number | null,
  clip: number | null,
) {
  if (track === null || original.revision === current.revision) return false;
  const a = original.tracks[track],
    b = current.tracks[track];
  return (
    !a ||
    !b ||
    a.name !== b.name ||
    a.kind !== b.kind ||
    (clip !== null &&
      (!!current.truncated ||
        JSON.stringify(a.clips[clip]) !== JSON.stringify(b.clips[clip])))
  );
}

// Short enough to hear quickly while the computer renders the whole song.
export function passage(time: number, duration: number) {
  const from = time >= duration - 0.05 ? 0 : Math.max(0, time);
  return { from, to: Math.min(duration, from + 20) };
}

export function effectAmount(amount: number, steps: number) {
  return Math.min(100, Math.max(0, Math.round(amount * 100) + steps * 5)) / 100;
}
export type UsageRow = {
  provider: string;
  turns: number;
  input: number;
  cached: number;
  output: number;
  seconds: number;
};
export function usageTotals(rows: UsageRow[]) {
  return rows.reduce(
    (sum, row) => ({
      turns: sum.turns + row.turns,
      tokens: sum.tokens + row.input + row.output,
    }),
    { turns: 0, tokens: 0 },
  );
}

export function speechProgress(
  stage: "preparing" | "downloading" | "listening",
  progress?: number,
) {
  const label =
    stage === "downloading"
      ? "Downloading speech model"
      : stage === "listening"
        ? "Transcribing"
        : "Preparing audio";
  return (
    label +
    (progress == null
      ? "…"
      : " · " + Math.round(Math.min(1, Math.max(0, progress)) * 100) + "%")
  );
}

/** A name for a copy that no other song has. */
export function copyName(name: string, names: string[]) {
  const base = name.replace(/ copy( \d+)?$/, "") + " copy";
  if (!names.includes(base)) return base;
  let n = 2;
  while (names.includes(base + " " + n)) n++;
  return base + " " + n;
}

/** A waiting message and its place in the queue the computer last sent. */
export type Waiting = { from: number; text: string };
export const waiting = (queue: string[]): Waiting[] =>
  queue.map((text, from) => ({ from, text }));
export function shift<T>(items: T[], from: number, by: number): T[] {
  const to = from + by;
  if (to < 0 || to >= items.length) return items;
  const next = items.slice();
  next.splice(to, 0, ...next.splice(from, 1));
  return next;
}
