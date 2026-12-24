import React, { useCallback, useEffect, useRef, useState } from "react";
import { Platform } from "react-native";
import {
  useAudioPlayer,
  useAudioPlayerStatus,
  setAudioModeAsync,
} from "expo-audio";
import { useFocusEffect } from "@react-navigation/native";
import { call, demo } from "./connect";
import { passage, type Song } from "./state";
import { loopSpan, loopStep, type Loop } from "./loop";
import { explain } from "./ui";

let transferId = Date.now();
function source(path: string | number) {
  return Platform.OS !== "web" &&
    typeof path === "string" &&
    path.startsWith("/")
    ? "file://" + path
    : path;
}

export function useMix(
  song: Song,
  verified: boolean,
  loop: boolean,
  range?: Loop,
) {
  const player = useAudioPlayer(null, { updateInterval: 50 });
  const state = useAudioPlayerStatus(player);
  const excerpt = useAudioPlayer(null, { updateInterval: 50 });
  const short = useAudioPlayerStatus(excerpt);
  const [passageError, setPassageError] = useState("");
  const [error, fail] = useState(""),
    [retry, set] = useState(0);
  const duration = song.duration;
  const playable =
    duration > 0 &&
    (song.lyrics.length > 0 || song.tracks.some((t) => t.clips.length));
  const [loading, wait] = useState(false);
  const lastRetry = useRef(0);
  const [received, progress] = useState(0);
  const [loadedRevision, loaded] = useState("");
  const ready =
    verified && loadedRevision === song.revision && state.isLoaded && !loading;

  const [start, offset] = useState<number>();
  const [pending, mark] = useState(false);
  const [cursor, move] = useState(0);
  const token = useRef(0);
  const wantsPlay = useRef(false);
  const inPassage = start !== undefined;
  // A new revision is on its way and the mix before it is still playing.
  const swapping =
    !ready &&
    !inPassage &&
    state.playing &&
    !!loadedRevision &&
    loadedRevision !== song.revision;
  const time = inPassage
    ? Math.min(duration, start + (short.currentTime || 0))
    : ready || swapping
      ? state.currentTime || 0
      : cursor;
  const playing = inPassage ? short.playing : state.playing;
  // Keep a seek target even when neither audio source has loaded yet.
  const position = useRef(0);
  const pause = useCallback(() => {
    ++token.current;
    wantsPlay.current = false;
    mark(false);
    move(position.current);
    player.pause();
    excerpt.pause();
  }, [player, excerpt]);
  useEffect(() => {
    // A range goes back on its own, so the player only repeats a whole song.
    player.loop = loop && !range;
  }, [loop, range, player]);
  const lastSongId = useRef(song.id);
  useEffect(() => {
    if (inPassage || ready || swapping) position.current = time;
  }, [time, inPassage, ready, swapping]);
  // Only pause and reset when switching to a different song. When the same song
  // gets a new revision (e.g. a fader move), keep playing the current mix until
  // the refreshed mix finishes downloading and hot-swaps in seamlessly.
  useEffect(() => {
    if (lastSongId.current === song.id) return;
    lastSongId.current = song.id;
    pause();
    setPassageError("");
    offset(undefined);
    move(0);
    position.current = 0;
    loaded("");
  }, [song.id, pause]);
  // Expose Now Playing controls on the iOS Lock Screen & Control Center.
  const activePlayer = inPassage ? excerpt : player;
  useEffect(() => {
    if (Platform.OS === "web") return;
    if (!playing) return;
    try {
      activePlayer.setActiveForLockScreen(
        true,
        {
          title: song.name || "Untitled",
          artist: `Vibe · ${Math.round(song.bpm)} BPM`,
        },
        {
          showSeekForward: true,
          showSeekBackward: true,
        },
      );
    } catch {}
  }, [playing, activePlayer, song.name, song.bpm]);
  useEffect(() => {
    if (!verified || !playable) {
      pause();
      wait(false);
      return;
    }
    const forced = retry !== lastRetry.current;
    lastRetry.current = retry;
    if (loadedRevision === song.revision && !forced) return;
    move(position.current);
    let active = true,
      current = true;
    const transfer = ++transferId;
    progress(0);
    let timer: ReturnType<typeof setTimeout>;
    async function update() {
      const result = await call<{ bytes: number }>({
        type: "core.progress",
        transfer,
      }).catch(() => null);
      if (!active) return;
      if (result?.bytes) progress(result.bytes);
      timer = setTimeout(update, 400);
    }
    if (!demo) timer = setTimeout(update, 400);
    wait(true);
    fail("");
    call<{ path: string | number }>({
      type: "preview",
      transfer,
      refresh: forced,
      id: song.id,
      revision: song.revision,
    })
      .then(({ path }) => {
        if (active) {
          // The handoff below resumes the new mix from here.
          move(position.current);
          player.replace(source(path));
          loaded(song.revision);
        }
      })
      .catch((e) => {
        if (active) fail(explain(e));
      })
      .finally(() => {
        active = false;
        clearTimeout(timer);
        if (current) wait(false);
      });
    return () => {
      active = current = false;
      clearTimeout(timer);
    };
  }, [verified, song.id, song.revision, retry, player, playable, pause]);

  // Keep the short player alive until the full file has loaded. A later seek,
  // stop or navigation invalidates both the snippet request and its handoff.
  useEffect(() => {
    if (!ready) return;
    setPassageError("");
    const request = ++token.current;
    const at = Math.min(
      duration,
      start === undefined ? cursor : start + excerpt.currentTime,
    );
    excerpt.pause();
    offset(undefined);
    mark(false);
    player
      .seekTo(at)
      .then(() => {
        if (request === token.current && wantsPlay.current) player.play();
      })
      .catch((e) => {
        if (request === token.current) fail(explain(e));
      });
    // Only switch on the transition to ready, never on playback ticks.
  }, [ready, player, excerpt]);
  async function playFrom(at: number) {
    const request = ++token.current;
    wantsPlay.current = true;
    setPassageError("");
    mark(true);
    try {
      await setAudioModeAsync({
        playsInSilentMode: true,
        shouldPlayInBackground: true,
      });
      if (request !== token.current) return;
      if (ready) {
        if (Math.abs(player.currentTime - at) > 0.05 || at === 0)
          await player.seekTo(at);
        if (request === token.current) player.play();
      } else {
        const range = passage(at, duration);
        const result = await call<{ path: string | number }>({
          type: "snippet",
          id: song.id,
          revision: song.revision,
          version: "current",
          track: null,
          ...range,
        });
        if (request !== token.current) return;
        excerpt.replace(source(result.path));
        offset(range.from);
        excerpt.play();
      }
    } catch (e) {
      if (request === token.current) {
        wantsPlay.current = false;
        setPassageError(explain(e));
      }
    } finally {
      if (request === token.current) mark(false);
    }
  }
  useEffect(() => {
    if (ready && state.didJustFinish && !loop) wantsPlay.current = false;
    if (
      !ready &&
      start !== undefined &&
      short.didJustFinish &&
      wantsPlay.current
    ) {
      const end = Math.min(duration, start + short.duration);
      offset(undefined);
      move(end);
      if (end < duration - 0.05 || loop) void playFrom(end);
      else wantsPlay.current = false;
    }
  }, [state.didJustFinish, short.didJustFinish, ready, start, loop]);
  function seek(t: number) {
    const at = Math.max(0, Math.min(duration, t));
    if (ready) {
      player.seekTo(at).catch((e) => fail(explain(e)));
      return;
    }
    const resume = wantsPlay.current;
    pause();
    offset(undefined);
    move(at);
    position.current = at;
    if (resume) void playFrom(at);
  }
  const span = React.useMemo(
    () => (loop && range && duration ? loopSpan(song, range) : undefined),
    [loop, range, song, duration],
  );
  const again = useRef(seek);
  again.current = seek;
  useEffect(() => {
    if (!span || !playing) return;
    const { back, wait } = loopStep(time, span);
    if (back) return again.current(span.from);
    if (wait === undefined) return;
    // The player reports about twenty times a second. Aim for the bar line.
    const timer = setTimeout(() => again.current(span.from), wait);
    return () => clearTimeout(timer);
  }, [span, playing, time]);
  function toggle() {
    if (!playable || !verified) return;
    if (playing || pending) return pause();
    if (inPassage && !ready && excerpt.currentTime < excerpt.duration - 0.05) {
      wantsPlay.current = true;
      void setAudioModeAsync({
        playsInSilentMode: true,
        shouldPlayInBackground: true,
      })
        .catch(() => {})
        .finally(() => {
          if (wantsPlay.current) excerpt.play();
        });
      return;
    }
    const past = span && time >= span.to - 0.05;
    void playFrom(past ? span.from : passage(time, duration).from);
  }
  return {
    player: inPassage ? excerpt : player,
    start: start ?? 0,
    playing,
    time,
    playable,
    seek,
    toggle,
    pause,
    pending,
    loading,
    received,
    error: passageError || error,
    retryMix: () => (passageError ? toggle() : set((n) => n + 1)),
  };
}
