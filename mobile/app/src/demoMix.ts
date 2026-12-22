import { Platform } from "react-native";
import { File, Paths } from "expo-file-system";
import { wav, initial } from "./midi/model";
import type { Song } from "./state";
let prior: string | undefined;
let generation = 0;
// The bundled demo has a stereo master only. A newly composed song has
// discrete instruments, so render its notes and faders for local playback.
export function renderDemo(song: Song) {
  const ratio = song.bpm / 60;
  const voices = song.tracks.flatMap((track, i) => {
    if (track.muted || (!track.solo && song.tracks.some((t) => t.solo)))
      return [];
    const sound = initial(song, i, null).sound;
    return track.clips.flatMap((clip) =>
      (clip.notes ?? []).map((n) => ({
        pitch: n.pitch,
        duration: (n.end - n.start) * ratio,
        start: n.start * ratio,
        velocity: n.velocity * 10 ** (track.volumeDb / 20),
        sound,
      })),
    );
  });
  const data = wav(voices, "keys", song.bpm, song.duration * ratio, 120);
  if (Platform.OS === "web") {
    if (prior) URL.revokeObjectURL(prior);
    return (prior = URL.createObjectURL(
      new Blob([data.buffer], { type: "audio/wav" }),
    ));
  }
  const file = new File(
    Paths.cache,
    "vibe-demo-" + (generation++ % 3) + ".wav",
  );
  file.writeSync(data);
  return file.uri;
}
const names = "C C D D E F F G G A A B".split(" ");
export function demoScore(song: Song, indices?: number[] | null) {
  const tracks = song.tracks
    .map((t, index) => ({ index, name: t.name }))
    .filter(({ index }) =>
      song.tracks[index].clips.some((c) => c.notes?.length),
    );
  const selected = tracks.filter((t) => !indices || indices.includes(t.index));
  if (!selected.length)
    throw Error("Add MIDI notes in Arrange to see a score.");
  const measures = Math.max(
    1,
    Math.min(128, Math.ceil((song.duration * song.bpm) / 240)),
  );
  const parts = selected.map((t) => {
    const events = song.tracks[t.index].clips
      .flatMap((c) => c.notes ?? [])
      .map((n) => ({
        at: Math.round((n.start * song.bpm) / 15),
        length: Math.max(1, Math.round(((n.end - n.start) * song.bpm) / 15)),
        pitch: n.pitch,
      }))
      .sort((a, b) => a.at - b.at);
    const clef =
      events[0].pitch < 55
        ? "<sign>F</sign><line>4</line>"
        : "<sign>G</sign><line>2</line>";
    let part = '<part id="P' + t.index + '">';
    for (let i = 0; i < measures; i++) {
      part += '<measure number="' + (i + 1) + '">';
      if (!i)
        part +=
          "<attributes><divisions>4</divisions><time><beats>4</beats><beat-type>4</beat-type></time><clef>" +
          clef +
          "</clef></attributes>";
      const stop = (i + 1) * 16;
      let pos = i * 16;
      function rest(n: number) {
        if (n > 0) part += "<note><rest/><duration>" + n + "</duration></note>";
      }
      for (const e of events) {
        if (e.at >= stop || e.at + e.length <= i * 16) continue;
        const at = Math.max(i * 16, e.at),
          n = Math.min(stop, e.at + e.length) - at;
        if (at < pos)
          part += "<backup><duration>" + (pos - at) + "</duration></backup>";
        else rest(at - pos);
        const p = e.pitch % 12;
        part +=
          "<note><pitch><step>" +
          names[p] +
          "</step>" +
          (names[p] === names[p - 1] ? "<alter>1</alter>" : "") +
          "<octave>" +
          (Math.floor(e.pitch / 12) - 1) +
          "</octave></pitch><duration>" +
          n +
          "</duration></note>";
        pos = at + n;
      }
      rest(stop - pos);
      part += "</measure>";
    }
    return part + "</part>";
  });
  const musicxml =
    '<score-partwise version="3.1"><part-list>' +
    selected
      .map(
        (t) =>
          '<score-part id="P' +
          t.index +
          '"><part-name>' +
          t.name
            .replaceAll("&", "&amp;")
            .replaceAll("<", "&lt;")
            .replaceAll(">", "&gt;") +
          "</part-name></score-part>",
      )
      .join("") +
    "</part-list>" +
    parts.join("") +
    "</score-partwise>";
  return { tracks, revision: song.revision, musicxml };
}
