// Keep demo sessions on the same cycle as skin::color.
const trackColor = (index: number) =>
  ["#a567ff", "#0deba5", "#ffa119", "#10c1ff", "#ff3d93", "#aef533"][index % 6];
import type { Thread, Turn, Track, Part, Song, SongEdit } from "./state";
const edits = new Map<string, Song>();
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
let proposals = 0;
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
  sound: ["audio", "audio", "bass", "keys", "drums", "drums", "drums", "audio"][i],
  color: trackColor(i),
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
            : 36 + i,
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
  const turn: Turn = {
    question,
    answer: "",
    workedSecs: 0,
    steps: [],
    checks: [],
  };
  t.turns.push(turn);
  timers.set(
    t,
    setTimeout(() => {
      t.busy = false;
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
      turn.answer = "I lowered @Bass by 2 dB for the first four bars.";
      t.pending = {
        id: "demo-" + ++proposals,
        summary: "Bass · Verse · −2 dB",
        changes: 1,
        parts: [
          card(2),
          { kind: "edit", track: 2, from: 0, to: 10, summary: "Verse" },
          roll,
          { kind: "audio", track: 2, from: 0, to: 10 },
        ],
      };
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
  const item = items.find((i) => i.id === r.id);
  if (!history.has(r.id))
    history.set(r.id, [
      {
        thread: "first",
        title: "Make the vocal stand out",
        queue: [],
        busy: false,
        pending: null,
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
        revision: "demo",
      };
      break;
    }
    case "list":
      result = { items };
      break;
    case "song.edit": {
      const { song } = await demoCall<{ song: Song }>({
        type: "song",
        id: r.id,
      });
      if (!item || song.revision !== r.revision)
        throw Error("Song changed. Reopen it to edit.");
      const e = r.edit!;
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
        tracks: (edits.get(r.id)?.tracks ?? tracks).map(
          (t, i) => "@" + t.name + " (track ID " + i + ")",
        ),
        skills: ["$mix", "$groove", "$sound-design", "$lyrics", "$harmony"],
      };
      break;
    case "producer.threads":
      result = {
        connected: true,
        threads: list.map((x) => ({
          ...x,
          pending: !!x.pending,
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
          pending: null,
          error: null,
          turns: [],
          queue: [],
        };
        list.unshift(t);
      }
      if (t.busy || t.pending) {
        t.queue.push(r.text!);
      } else begin(t, r.text!);
      result = { thread: t.thread };
      break;
    case "producer.stop":
      clearTimeout(timers.get(t));
      t.busy = false;
      t.startedAt = null;
      t.live = null;
      t.turns.at(-1)!.answer = "Stopped.";
      next(t);
      break;
    case "producer.decide":
      if (!t.pending || r.proposal !== t.pending.id)
        throw new Error("This proposal changed. Review the latest one.");
      t.pending = null;
      t.turns.at(-1)!.answer += r.keep
        ? "\n\nChanges kept."
        : "\n\nChanges discarded.";
      next(t);
      break;
  }
  return JSON.parse(JSON.stringify(result));
}
export type RequestData = {
  choice?: import("./ProducerTools").Choice;
  tracks?: number[] | null;
  type: string;
  edit?: SongEdit;
  name?: string;
  bpm?: number;
  id: string;
  thread?: string | null;
  text?: string;
  keep?: boolean;
  proposal?: string;
  revision?: string;
  track?: number | null;
  from?: number;
  to?: number;
  version?: "current" | "proposal";
};
