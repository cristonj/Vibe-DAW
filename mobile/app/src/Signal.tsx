import React, { useEffect, useRef } from "react";
import { Animated } from "react-native";
import { type AudioPlayer, useAudioSampleListener } from "expo-audio";
import type { Song } from "./state";
import { dotPulse, downbeat, musicalPosition } from "./motion";

export function createSignal() {
  const lift = Array.from({ length: 4 }, () => new Animated.Value(0)),
    dot = new Animated.Value(1);
  const listeners = new Set<() => void>();
  let peak = 0;
  function set(value: number, at: number) {
    peak = value;
    dot.setValue(dotPulse(at, peak));
    lift.forEach((v, i) => v.setValue(-downbeat(at, peak, i)));
    listeners.forEach((cb) => cb());
  }
  return {
    lift,
    dot,
    set,
    read: () => peak,
    subscribe: (cb: () => void) => {
      listeners.add(cb);
      return () => {
        listeners.delete(cb);
      };
    },
  };
}
export type Signal = ReturnType<typeof createSignal>;
// One PCM listener for the whole studio. Meter refreshes do not redraw the song.
export const Monitor = React.memo(function Monitor({
  signal,
  player,
  start,
  song,
}: {
  signal: Signal;
  player: AudioPlayer;
  start: number;
  song: Song;
}) {
  const last = useRef(0),
    max = useRef(0);
  const current = useRef(song);
  current.current = song;
  useAudioSampleListener(player, (sample) => {
    const now = Date.now();
    for (const channel of sample.channels)
      for (let i = 0; i < channel.frames.length; i++)
        max.current = Math.max(max.current, Math.abs(channel.frames[i]));
    if (now - last.current < 30) return;
    last.current = now;
    const at = musicalPosition(
      current.current,
      start + player.currentTime,
    ).since;
    signal.set(Math.min(1, max.current), at);
    max.current = 0;
  });
  useEffect(() => () => signal.set(0, 0), [signal]);
  return null;
});
