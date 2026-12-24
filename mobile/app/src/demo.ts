// Keep demo sessions on the same cycle as skin::color.
const trackColor = (index: number) =>
  ["#a458ff", "#00f09c", "#ffb000", "#14b0ff", "#ff3080", "#beff1e"][index % 6];
import { pitchName } from "./midi/model.ts";
import type { Thread, Turn, Track, Part, Song, SongEdit } from "./state";
const edits = new Map<string, Song>();
type Past = { label: string; song: Song };
const past = new Map<string, { back: Past[]; ahead: Past[] }>();
function steps(id: string) {
  if (!past.has(id)) past.set(id, { back: [], ahead: [] });
  return past.get(id)!;
}
function describe(e: SongEdit, song: Song): string {
  switch (e.kind) {
    case "all":
      return describe(e.edits[0], song);
    case "mix":
      return "Mix " + song.tracks[e.track]?.name;
    case "insert":
      return "Effects on " + song.tracks[e.track]?.name;
    case "master":
      return "Master level";
    case "rack":
      return "Rack steps";
    case "midi":
      return e.clip === null ? "Add clip" : "Edit notes";
    case "rename":
      return "Rename song";
    case "take":
      return "Add take";
    default:
      return "Lyrics";
  }
}
const items = ["Last Light", "Radio Silence", "The Long Way"].map(
  (name, i) => ({
    name,
    id: String(i),
    revision: "demo",
    bpm: 96,
    updatedAt: Date.now() - [300000, 7200000, 86400000][i],
  }),
);
const lyrics = [
  "Meet me by the water",
  "When the city sleeps",
  "All the light we borrowed",
  "Is ours to keep",
  "Hold on to the last light",
  "Let it wash away",
  "Every mile between us",
  "Every word we saved",
].map((text, i) => {
  const start = i * 2.5,
    parts = text.split(" "),
    d = 2.5 / parts.length;
  return {
    text,
    start,
    end: start + 2.5,
    words: parts.map((text, j) => ({
      text,
      start: start + j * d,
      end: start + (j + 1) * d,
    })),
  };
});
const history = new Map<string, Thread[]>();
const timers = new Map<Thread, ReturnType<typeof setTimeout>>();
const tracks: Track[] = [
  "Lead vocal",
  "Guitars",
  "Bass",
  "Keys",
  "Kick",
  "Snare",
  "Hi-hat",
  "Harmony",
].map((name, i) => ({
  name,
  kind: i === 0 || i === 1 || i === 7 ? "audio" : "midi",
  sound: ["audio", "audio", "bass", "keys", "drums", "drums", "drums", "audio"][
    i
  ],
  color: trackColor(i),
  effects: [
    { name: "Drive", amount: 0 },
    { name: "Delay", amount: 0.1 },
    { name: "Space", amount: 0.25 },
    { name: "Compressor", amount: 0.65 },
    { name: "Studio EQ", bypass: false },
  ],
  muted: i === 7,
  solo: false,
  volumeDb: [-3, -8, -5, -9, -4, -6, -14, -12][i],
  pan: [0, -0.32, 0, 0.18, 0, 0.12, 0.42, -0.22][i],
  clips: Array.from({ length: 4 }, (_, j) => {
    const start = 5 * j;
    const count = [0, 0, 8, 8, 8, 4, 16, 0][i];
    return {
      name: [
        ["Verse", "Refrain"],
        ["Am / F", "C / G"],
        ["Root", "Walk"],
        ["Piano", "Lift"],
        ["Pulse", "Pulse"],
        ["Backbeat", "Fill"],
        ["Eighths", "Open"],
        ["Double", "High"],
      ][i][j % 2],
      start,
      end: start + 5,
      peaks: count
        ? undefined
        : Array.from(
            { length: 52 },
            (_, k) =>
              0.1 +
              0.86 *
                Math.abs(Math.sin(k * 0.19 + i + j) * Math.cos(k * 1.8 + j)),
          ),
      notes: Array.from({ length: count }, (_, k) => ({
        pitch:
          i < 4
            ? [45, 40, 45, 36, 41, 36, 41, 48][k] + (i === 3 ? 24 : 0)
            : [36, 38, 42][i - 4],
        start: start + (5 * k) / count,
        end: start + (5 * (k + 0.77)) / count,
        velocity: 0.8,
      })),
    };
  }).filter(
    (_, j) =>
      !((i === 7 && j < 2) || (i === 5 && j === 0) || (i === 1 && j === 2)),
  ),
}));
const card = (track: number): Part => ({
  ...tracks[track],
  kind: "track",
  track,
});
const roll: Part = {
  kind: "notes",
  track: 2,
  from: 0,
  to: 5,
  bpm: 96,
  notes: tracks[2].clips[0].notes!,
};
function begin(t: Thread, question: string) {
  t.busy = true;
  t.startedAt = t.updatedAt = Date.now();
  const steps = ["Checked track levels", "Compared verse and chorus"];
  t.live = { steps, text: "" };
  t.plan = [
    { step: "Check track levels", status: "done" },
    { step: "Compare verse and chorus", status: "doing" },
  ];
  const turn: Turn = {
    question,
    answer: "",
    workedSecs: 0,
    origin: "Demo Producer",
    steps: [],
    checks: [],
  };
  t.turns.push(turn);
  timers.set(
    t,
    setTimeout(() => {
      t.busy = false;
      t.plan = null;
      t.live = null;
      t.startedAt = null;
      t.updatedAt = Date.now();
      turn.steps = steps;
      turn.workedSecs = 5;
      if (/^(what|why|how|plan|suggest)\b/i.test(question)) {
        turn.answer =
          "Start with @Bass. Leave the chorus alone and lower the verse by 2 dB.";
        turn.parts = [card(2), roll];
        next(t);
        return;
      }
      turn.summary = "Bass · First four bars lowered by 2 dB";
      turn.answer = "I lowered @Bass by 2 dB for the first four bars.";
      turn.parts = [
        card(2),
        { kind: "edit", track: 2, from: 0, to: 10, summary: "Verse" },
        roll,
        { kind: "audio", track: 2, from: 0, to: 10 },
      ];
      next(t);
    }, 5000),
  );
}
function next(t: Thread) {
  const q = t.queue.shift();
  if (q) begin(t, q);
}
export async function demoCall<T>(r: RequestData): Promise<T> {
  if (r.type === "song.new") {
    const item = {
      id: String(items.length),
      name: r.name!,
      bpm: r.bpm!,
      revision: "demo",
      updatedAt: Date.now(),
    };
    items.unshift(item);
    const song: Song = {
      ...item,
      duration: (16 * 60) / item.bpm,
      masterDb: 0,
      undo: null,
      redo: null,
      key: "C major",
      meter: [4, 4],
      sections: [],
      tracks: [],
      lyrics: [],
    };
    edits.set(item.id, song);
    history.set(item.id, []);
    return JSON.parse(JSON.stringify({ song }));
  }
  if (r.type === "song.copy") {
    const { song } = await demoCall<{ song: Song }>({ type: "song", id: r.id });
    const item = {
      id: String(Date.now()),
      name: r.name!,
      bpm: song.bpm,
      revision: "demo",
      updatedAt: Date.now(),
    };
    items.unshift(item);
    const copy = { ...song, ...item, undo: null, redo: null };
    edits.set(item.id, copy);
    return JSON.parse(JSON.stringify({ song: copy }));
  }
  if (r.type === "song.delete") {
    const at = items.findIndex((i) => i.id === r.id);
    if (at >= 0) items.splice(at, 1);
    edits.delete(r.id);
    return {} as T;
  }
  const item = items.find((i) => i.id === r.id);
  if (!history.has(r.id))
    history.set(r.id, [
      {
        thread: "first",
        title: "Make the vocal stand out",
        queue: [],
        busy: false,
        error: null,
        live: null,
        startedAt: null,
        updatedAt: Date.now() - 1500000,
        turns: [
          {
            question: "Can you suggest a lift into the chorus?",
            answer:
              "Hold the last bar on **E** so it pulls back to A minor:\n\n```chords\nVerse    Am  F  C  G\nLift     Dm  F  E  E\nChorus   Am  F  C  G\n```\n\n- Drop the drums for the final two beats\n- Let the vocal pick up into the downbeat",
            parts: [card(2), roll],
            workedSecs: 21,
            steps: [
              "Read the chords in 16 bars",
              "Compared the verse and chorus",
            ],
            checks: [],
          },
          {
            question: "What would help the vocal cut through?",
            answer:
              "The vocal sits behind @Guitars. **Pull them back 1 dB** during the verse and keep the chorus wide.",
            parts: [
              card(1),
              {
                kind: "chart",
                title: "Verse peaks",
                unit: "dB",
                style: "bars",
                labels: ["Vocal", "Guitars", "Bass", "Keys"],
                values: [-9, -7, -10, -14],
              },
            ],
            workedSecs: 12,
            origin: "Demo Producer",
            steps: ["Inspected 4 tracks", "Measured vocal levels"],
            checks: ["No clipping"],
          },
        ],
      },
    ]);
  const list = history.get(r.id)!;
  let t = list.find((x) => x.thread === r.thread)!;
  let result: unknown = {};
  switch (r.type) {
    case "score": {
      if (edits.has(r.id) && Number(r.id) >= 3)
        return (await import("./demoMix")).demoScore(
          edits.get(r.id)!,
          r.tracks,
        ) as T;
      // Positions in the demo song's track list. Only MIDI tracks have a score.
      const tracks = [
        { index: 2, name: "Bass", octave: 2, clef: ["F", 4] },
        { index: 3, name: "Keys", octave: 4, clef: ["G", 2] },
      ];
      const parts = tracks.filter(
        (t) => !r.tracks || r.tracks.includes(t.index),
      );
      const musicxml =
        '<score-partwise version="3.1"><part-list>' +
        parts
          .map(
            (t) =>
              '<score-part id="P' +
              t.index +
              '"><part-name>' +
              t.name +
              "</part-name></score-part>",
          )
          .join("") +
        "</part-list>" +
        parts
          .map(
            (t) =>
              '<part id="P' +
              t.index +
              '"><measure number="1"><attributes><divisions>1</divisions><time><beats>4</beats><beat-type>4</beat-type></time><clef><sign>' +
              t.clef[0] +
              "</sign><line>" +
              t.clef[1] +
              "</line></clef></attributes>" +
              ["A", "E", "A", "C", "F", "C", "F", "C"]
                .map(
                  (n, i) =>
                    (i === 4 ? '</measure><measure number="2">' : "") +
                    "<note><pitch><step>" +
                    n +
                    "</step><octave>" +
                    (t.octave + (i === 7 ? 1 : 0)) +
                    "</octave></pitch><duration>1</duration><type>quarter</type></note>",
                )
                .join("") +
              "</measure></part>",
          )
          .join("") +
        "</score-partwise>";
      result = {
        type: "result",
        tracks: tracks.map(({ index, name }) => ({ index, name })),
        musicxml,
        chords: r.chords
          ? [
              {
                bar: 1,
                name: "Am",
                shape: {
                  base: 1,
                  rows: 4,
                  open: [64, 59, 55, 50, 45, 40],
                  strings: [[0, 0], [1, 1], [2, 3], [2, 2], [0, 0], null],
                },
              },
              {
                bar: 1,
                name: "F",
                shape: {
                  base: 1,
                  rows: 4,
                  open: [64, 59, 55, 50, 45, 40],
                  strings: [
                    [1, 1],
                    [1, 1],
                    [2, 2],
                    [3, 4],
                    [3, 3],
                    [1, 1],
                  ],
                  barre: [1, 0, 5],
                },
              },
              { bar: 2, name: "Am" },
              {
                bar: 2,
                name: "Dm",
                shape: {
                  base: 5,
                  rows: 4,
                  open: [64, 59, 55, 50, 45, 40],
                  strings: [[5, 1], [6, 2], [7, 4], [7, 3], [5, 1], null],
                  barre: [5, 0, 4],
                },
              },
            ]
          : undefined,
        revision: "demo",
      };
      break;
    }
    case "speech.start":
      result = { job: "demo" };
      break;
    case "speech.status":
      result = { stage: "done" };
      break;
    case "speech.cancel":
      result = {};
      break;
    case "rack": {
      const { song } = await demoCall<{ song: Song }>({
        type: "song",
        id: r.id,
      });
      const step = 15 / song.bpm,
        start = (r.bar! - 1) * 16 * step;
      result = {
        last: Math.max(1, Math.ceil(song.duration / (16 * step))),
        rows: song.tracks.flatMap((t, track) => {
          if (t.kind !== "midi") return [];
          const notes = t.clips.flatMap((c) => c.notes ?? []),
            pitch = notes[0]?.pitch ?? 60;
          return [
            {
              track,
              pitch,
              name:
                t.sound === "drums" ? t.name : t.name + " " + pitchName(pitch),
              hits: Array.from({ length: 16 }, (_, i) =>
                notes.some(
                  (n) =>
                    n.pitch === pitch &&
                    Math.floor((n.start - start) / step + 0.001) === i,
                ),
              ),
            },
          ];
        }),
      };
      break;
    }
    case "usage":
      result = {
        spans: [7, 30, 0].map((days, i) => ({
          days,
          rows: ["OpenAI", "Claude", "Google"].map((provider, j) => ({
            provider,
            turns: (8 - j) * (i + 1),
            input: (15024 - j * 2050) * (i + 1),
            cached: 1800 * (i + 1),
            output: 2101 * (i + 1),
            seconds: 138 * (i + 1),
          })),
        })),
      };
      break;
    case "list":
      result = { items };
      break;
    case "song.edit": {
      const found = await demoCall<{ song: Song }>({ type: "song", id: r.id });
      let { song } = found;
      if (!item || song.revision !== r.revision)
        throw Error("Song changed. Reopen it to edit.");
      const { back, ahead } = steps(r.id),
        was: Song = JSON.parse(JSON.stringify(song));
      const undoing = r.edit!.kind === "undo";
      if (undoing || r.edit!.kind === "redo") {
        const step = (undoing ? back : ahead).pop();
        if (!step) throw Error("Nothing left to " + r.edit!.kind + ".");
        (undoing ? ahead : back).push({ label: step.label, song: was });
        song = step.song;
      } else {
        const label = describe(r.edit!, song);
        // A fader ride undoes as one change.
        if (!label.startsWith("M") || back.at(-1)?.label !== label)
          back.push({ label, song: was });
        ahead.length = 0;
      }
      for (const e of r.edit!.kind === "all" ? r.edit!.edits : [r.edit!]) {
        if (e.kind === "rename") song.name = e.name;
        if (e.kind === "master") song.masterDb = e.volumeDb;
        if (e.kind === "take") {
          const start = Math.max(0, (e.startBeat * 60) / song.bpm);
          const clip = { name: e.name, start, end: start + 5 };
          const t = e.track === null ? undefined : song.tracks[e.track];
          if (t) t.clips.push(clip);
          else
            song.tracks.push({
              name: e.name,
              kind: "audio",
              color: trackColor(song.tracks.length),
              solo: false,
              muted: false,
              volumeDb: 0,
              pan: 0,
              clips: [clip],
            });
        }
        if (e.kind === "rack") {
          const clips = song.tracks[e.track].clips,
            step = 15 / song.bpm,
            bar = (e.bar - 1) * 16 * step;
          for (const i of e.steps) {
            const start = bar + i * step;
            let clip = clips.find((c) => start >= c.start && start < c.end);
            if (!clip) {
              clip = {
                name: "Pattern",
                start: bar,
                end: bar + 16 * step,
                notes: [],
              };
              clips.push(clip);
            }
            const notes = (clip.notes ??= []);
            const keep = notes.filter(
              (n) =>
                n.pitch !== e.pitch ||
                Math.floor((n.start - bar) / step + 0.001) !== i,
            );
            if (keep.length === notes.length)
              keep.push({
                pitch: e.pitch,
                start,
                end: start + step,
                velocity: 0.8,
              });
            clip.notes = keep;
          }
        }
        if (e.kind === "insert")
          song.tracks[e.track].effects![e.slot].amount = e.amount;
        if (e.kind === "heard") {
          if (song.lyrics.length)
            throw Error("These bars already have lyrics.");
          song.lyrics = lyrics;
        }
        if (e.kind === "lyrics") song.lyrics = e.lines;
        if (e.kind === "mix") {
          const { kind, track, ...patch } = e;
          Object.assign(song.tracks[track], patch);
        }
        if (e.kind === "midi") {
          if (e.track === null)
            song.tracks.push({
              name: e.name,
              kind: "midi",
              sound: e.sound,
              color: trackColor(song.tracks.length),
              solo: false,
              muted: false,
              volumeDb: 0,
              pan: 0,
              clips: [],
            });
          const t = song.tracks[e.track ?? song.tracks.length - 1];
          const sec = 60 / song.bpm;
          const start = e.startBeat * sec,
            end = start + e.beats * sec;
          t.clips[e.clip ?? t.clips.length] = {
            name: e.name,
            startBeat: e.startBeat,
            beats: e.beats,
            start,
            end,
            notes: e.notes.map((n) => ({
              pitch: n.pitch,
              velocity: n.velocity,
              start: start + n.start * sec,
              end: start + (n.start + n.duration) * sec,
              beat: n.start,
              duration: n.duration,
            })),
          };
          song.duration = Math.max(song.duration, end);
        }
      }
      item.name = song.name;
      item.updatedAt = Date.now();
      song.undo = back.at(-1)?.label ?? null;
      song.redo = ahead.at(-1)?.label ?? null;
      song.duration = Math.max(song.duration, ...song.lyrics.map((l) => l.end));
      item.revision = song.revision = String(Date.now());
      edits.set(song.id, song);
      result = { song };
      break;
    }
    case "song":
      result = edits.has(r.id)
        ? { song: edits.get(r.id) }
        : {
            song: {
              ...item,
              masterDb: 0,
              undo: null,
              redo: null,
              key: "A minor",
              duration: 20,
              lyrics,
              sections: [
                { start: 0, text: "Verse" },
                { start: 10, text: "Chorus" },
              ],
              tracks,
              meter: [4, 4],
            },
          };
      break;
    case "snippet":
    case "preview":
      if (edits.has(r.id) && Number(r.id) >= 3)
        return {
          path: (await import("./demoMix")).renderDemo(edits.get(r.id)!),
        } as T;
      result = { path: require("../assets/demo.wav") };
      break;
    case "producer.options":
      result = {
        provider: "Demo",
        model: "demo",
        effort: null,
        models: [{ id: "demo", name: "Demo Producer", efforts: null }],
        providers: [
          {
            provider: "Demo",
            models: [{ id: "demo", name: "Demo Producer", efforts: null }],
            sharing: null,
          },
        ],
        tracks: (edits.get(r.id)?.tracks ?? tracks).map(
          (t, i) => "@" + t.name + " (track ID " + i + ")",
        ),
        skills: ["$mix", "$groove", "$sound-design", "$lyrics", "$harmony"],
      };
      break;
    case "producer.threads":
      result = {
        connected: true,
        search: true,
        threads: list
          .filter((x) =>
            [x.title, ...x.turns.flatMap((t) => [t.question, t.answer])].some(
              (text) =>
                text
                  .toLowerCase()
                  .includes(r.query?.trim().toLowerCase() ?? ""),
            ),
          )
          .map((x) => ({
            ...x,
            preview: x.turns.at(-1)?.answer,
          })),
      };
      break;
    case "producer.thread":
      result = { thread: t };
      break;
    case "producer.send":
      if (!t) {
        t = {
          thread: String(Date.now()),
          title: r.text!,
          busy: false,
          live: null,
          error: null,
          turns: [],
          queue: [],
        };
        list.unshift(t);
      }
      if (t.busy) {
        t.queue.push(r.text!);
      } else begin(t, r.text!);
      result = { thread: t.thread };
      break;
    case "producer.answer":
      if (t) t.question = null;
      result = {};
      break;
    case "producer.queue":
      if (JSON.stringify(t.queue) !== JSON.stringify(r.was))
        throw Error("Producer already started one of these.");
      t.queue = r.now!.map((q) => q.text);
      break;
    case "producer.stop":
      clearTimeout(timers.get(t));
      t.busy = false;
      t.startedAt = null;
      t.live = null;
      t.turns.at(-1)!.answer = "Stopped.";
      next(t);
      break;
  }
  return JSON.parse(JSON.stringify(result));
}
export type RequestData = {
  query?: string;
  includeArchived?: boolean;
  recording?: string;
  bar?: number;
  job?: string;
  chords?: boolean;
  reading?: import("./score/types").ReadingRequest;
  transfer?: number;
  refresh?: boolean;
  knownRevision?: string;
  choice?: import("./ProducerTools").Choice;
  history?: "share" | "skip";
  tracks?: number[] | null;
  type: string;
  edit?: SongEdit;
  name?: string;
  bpm?: number;
  id: string;
  thread?: string | null;
  text?: string;
  revision?: string;
  track?: number | null;
  from?: number;
  to?: number;
  version?: "current";
  was?: string[];
  now?: import("./state").Waiting[];
};
