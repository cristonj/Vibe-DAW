import { useEffect, useRef, useState } from "react";
import { Platform } from "react-native";
import { createAudioPlayer, setAudioModeAsync } from "expo-audio";
import { File, Paths } from "expo-file-system";
import type { MidiEdit } from "../state";
import { wav, type Tone } from "./model";

export function usePreview(onError: (message: string) => void) {
  const cleanup = useRef(() => {}),
    generation = useRef(0);
  const [playing, setPlaying] = useState(false);
  function stop() {
    generation.current++;
    cleanup.current();
    cleanup.current = () => {};
    setPlaying(false);
  }
  useEffect(
    () => () => {
      generation.current++;
      cleanup.current();
    },
    [],
  );
  async function play(
    notes: Tone[],
    sound: MidiEdit["sound"],
    bpm: number,
    beats: number,
    pattern = false,
  ) {
    stop();
    const id = generation.current;
    function fail() {
      if (id !== generation.current) return;
      stop();
      onError("Couldn’t play the preview. Try again.");
    }
    try {
      setPlaying(pattern);
      const data = wav(notes, sound, bpm, beats);
      if (Platform.OS === "web") {
        const url = URL.createObjectURL(
          new Blob([data.buffer], { type: "audio/wav" }),
        );
        const audio = new Audio(url);
        cleanup.current = () => {
          audio.onended = audio.onerror = null;
          audio.pause();
          // Cancel an in-flight fetch before releasing a rapidly retriggered note.
          audio.removeAttribute("src");
          audio.load();
          URL.revokeObjectURL(url);
        };
        audio.onended = () => {
          if (id === generation.current) stop();
        };
        audio.onerror = fail;
        await audio.play();
      } else {
        await setAudioModeAsync({ playsInSilentMode: true });
        if (id !== generation.current) return;
        const file = new File(
          Paths.cache,
          "midi-" + Date.now() + "-" + id + ".wav",
        );
        cleanup.current = () => {
          if (file.exists) file.delete();
        };
        file.writeSync(data);
        const player = createAudioPlayer(file.uri, { updateInterval: 100 });
        const remove = cleanup.current;
        cleanup.current = () => {
          player.remove();
          remove();
        };
        player.addListener("playbackStatusUpdate", (s) => {
          if (id !== generation.current) return;
          if (s.didJustFinish) stop();
          else if (s.playbackState === "error") fail();
        });
        player.play();
      }
    } catch {
      fail();
    }
  }
  return { play, playing, stop };
}
