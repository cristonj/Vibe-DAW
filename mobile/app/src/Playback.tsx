import React, { createContext, useCallback, useContext, useState } from "react";
import { Pressable, View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { useMix } from "./useMix";
import type { Loop } from "./loop";
import { musicalPosition } from "./motion";
import { IconPause, IconPlay } from "./icons";
import { Txt, s } from "./ui";
import { c, tabular } from "./theme";
import type { Song } from "./state";

const EMPTY: Song = {
  id: "",
  name: "",
  revision: "",
  bpm: 120,
  key: "C major",
  duration: 0,
  updatedAt: 0,
  meter: [4, 4],
  tempo: [],
  sections: [],
  lyrics: [],
  tracks: [],
};

type Mix = ReturnType<typeof useMix>;
type PlaybackValue = Mix & {
  song: Song | null;
  verified: boolean;
  loop: boolean;
  /** Bars that repeat instead of the whole song. */
  range?: Loop;
  setLoop: (on: boolean, range?: Loop) => void;
  bind: (song: Song, verified: boolean) => void;
};

const PlaybackContext = createContext<PlaybackValue | null>(null);

export function PlaybackProvider({ children }: { children: React.ReactNode }) {
  const [song, setSong] = useState<Song | null>(null);
  const [verified, setVerified] = useState(false);
  const [{ loop, range }, repeat] = useState<{ loop: boolean; range?: Loop }>({
    loop: false,
  });
  const setLoop = useCallback(
    (loop: boolean, range?: Loop) => repeat({ loop, range }),
    [],
  );
  const id = song?.id;
  // Bars from one song mean nothing in another.
  React.useEffect(() => repeat({ loop: false }), [id]);
  const bind = useCallback((next: Song, isVerified: boolean) => {
    setSong((prev) =>
      prev &&
      prev.id === next.id &&
      prev.revision === next.revision &&
      prev.updatedAt === next.updatedAt
        ? prev
        : next,
    );
    setVerified(isVerified);
  }, []);
  const mix = useMix(song ?? EMPTY, verified && song !== null, loop, range);
  return (
    <PlaybackContext.Provider
      value={{ ...mix, song, verified, loop, range, setLoop, bind }}
    >
      {children}
    </PlaybackContext.Provider>
  );
}

export function usePlayback() {
  const ctx = useContext(PlaybackContext);
  if (!ctx) throw new Error("usePlayback must be used inside PlaybackProvider");
  return ctx;
}

function clock(n: number) {
  return Math.floor(n / 60) + ":" + String(Math.floor(n % 60)).padStart(2, "0");
}

/** Persistent bottom mini-player shown outside the Song screen while a track is loaded. */
export function MiniPlayer({ onOpen }: { onOpen: (song: Song) => void }) {
  const { song, playing, time, playable, toggle, pending } = usePlayback();
  const insets = useSafeAreaInsets();
  if (!song || !playable) return null;
  const duration = Math.max(0.01, song.duration);
  const pct = Math.max(0, Math.min(1, time / duration));
  const pos = musicalPosition(song, time);
  return (
    <View
      pointerEvents="box-none"
      style={{
        position: "absolute",
        left: 10,
        right: 10,
        bottom: Math.max(10, insets.bottom + 6),
      }}
    >
      <View
        style={{
          backgroundColor: c.card,
          borderWidth: 1,
          borderColor: c.border,
          borderRadius: 14,
          overflow: "hidden",
          shadowColor: "#000",
          shadowOpacity: 0.45,
          shadowRadius: 16,
          shadowOffset: { width: 0, height: 6 },
        }}
      >
        <View style={{ height: 2.5, backgroundColor: c.subtle }}>
          <View
            style={{
              height: 2.5,
              width: `${pct * 100}%`,
              backgroundColor: c.primary,
            }}
          />
        </View>
        <View
          style={[
            s.row,
            { paddingHorizontal: 14, paddingVertical: 6, gap: 12 },
          ]}
        >
          <Pressable
            accessibilityRole="button"
            accessibilityLabel={"Open " + (song.name || "Untitled")}
            onPress={() => onOpen(song)}
            style={{ flex: 1, minHeight: 44, justifyContent: "center" }}
          >
            <Txt weight="bold" numberOfLines={1}>
              {song.name || "Untitled"}
            </Txt>
            <Txt role="micro" color={c.muted} style={tabular} numberOfLines={1}>
              {`Bar ${pos.bar}.${pos.unit} · ${clock(time)} / ${clock(song.duration)}`}
            </Txt>
          </Pressable>
          <Pressable
            accessibilityRole="button"
            accessibilityLabel={playing ? "Pause" : "Play"}
            onPress={toggle}
            style={{
              width: 44,
              height: 44,
              borderRadius: 22,
              backgroundColor: playing ? c.primary : c.subtle,
              alignItems: "center",
              justifyContent: "center",
            }}
          >
            {playing || pending ? (
              <IconPause size={20} color={c.onPrimary} />
            ) : (
              <IconPlay size={20} color={c.foreground} />
            )}
          </Pressable>
        </View>
      </View>
    </View>
  );
}
