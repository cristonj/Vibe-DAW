import React from "react";
import { ScrollView, Text } from "react-native";
import { c, font } from "../theme";
import { Key } from "../Hardware";
import type { ScoreTrack } from "./types";
function Chip({
  label,
  selected,
  on,
}: {
  label: string;
  selected: boolean;
  on: () => void;
}) {
  return (
    <Key label={label} active={selected} on={on} style={{ minHeight: 44 }}>
      <Text
        numberOfLines={1}
        style={{
          maxWidth: 180,
          fontSize: 13,
          fontFamily: font.bold,
          color: selected ? c.foreground : c.muted,
        }}
      >
        {label}
      </Text>
    </Key>
  );
}
/** `selected` is null for every MIDI track. Removing the last track returns to
 * that. A song of recordings shows the one the computer opened instead. */
export default function ScorePicker({
  tracks,
  selected,
  shown,
  onChange,
}: {
  tracks: ScoreTrack[];
  shown?: number[];
  selected: number[] | null;
  onChange: (tracks: number[] | null) => void;
}) {
  const audio = tracks.some((t) => t.audio);
  const midi = tracks.some((t) => !t.audio);
  const lit = selected ?? (midi ? null : shown);
  function toggle(index: number) {
    const next = selected?.includes(index)
      ? selected.filter((i) => i !== index)
      : [...(selected ?? []), index].sort((a, b) => a - b);
    onChange(next.length ? next : null);
  }
  return (
    <ScrollView
      horizontal
      showsHorizontalScrollIndicator={false}
      style={{ flexGrow: 0 }}
      contentContainerStyle={{
        gap: 8,
        paddingHorizontal: 8,
        paddingVertical: 6,
      }}
    >
      {midi && (
        <Chip
          label={audio ? "All MIDI" : "All"}
          selected={!selected}
          on={() => onChange(null)}
        />
      )}
      {tracks.map((t) => (
        <Chip
          key={t.index}
          label={t.name}
          selected={!!lit?.includes(t.index)}
          on={() => toggle(t.index)}
        />
      ))}
    </ScrollView>
  );
}
