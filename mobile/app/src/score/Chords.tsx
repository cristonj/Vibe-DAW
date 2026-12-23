import React from "react";
import { FlatList, Pressable, View } from "react-native";
import Svg, {
  Circle,
  Defs,
  G,
  Line,
  LinearGradient,
  Rect,
  Stop,
  Text,
} from "react-native-svg";
import { c } from "../theme";
import { Txt } from "../ui";
import type { Chord } from "./types";
const notes = ["C", "C♯", "D", "E♭", "E", "F", "F♯", "G", "A♭", "A", "B♭", "B"];
function Neck({ shape }: { shape: NonNullable<Chord["shape"]> }) {
  const { strings, base, rows, barre, open } = shape;
  const n = strings.length,
    w = 16 * n,
    left = base === 1 ? 4 : 27;
  const x = (i: number) => left + w - 8 - 16 * i,
    y = (fret: number) => 17 + ((fret - base + 0.5) * 80) / rows;
  function finger(f: number, a: number, b: number, num: number) {
    return (
      <G>
        <Rect
          x={x(b) - 7}
          y={y(f) - 7}
          width={x(a) - x(b) + 14}
          height={14}
          rx={7}
          fill={c.primary}
          stroke={c.screen}
        />
        {num > 0 && (
          <Text
            x={(x(a) + x(b)) / 2}
            y={y(f) + 4}
            textAnchor="middle"
            fontSize={11}
            fontWeight="bold"
            fill={c.screen}
          >
            {num}
          </Text>
        )}
      </G>
    );
  }
  const id = "wood" + React.useId().replace(/[^a-z0-9]/gi, "");
  return (
    <Svg width={w + left + 4} height={116}>
      <Defs>
        <LinearGradient id={id} x1="0%" y1="0%" x2="100%" y2="0%">
          {["#5d3a2a", "#4c2e20", "#3c2317", "#533223"].map((color, i) => (
            <Stop key={i} offset={i / 3} stopColor={color} />
          ))}
        </LinearGradient>
      </Defs>
      <Rect
        x={left}
        y={17}
        width={w}
        height={80}
        fill={"url(#" + id + ")"}
        rx={3}
      />
      {base === 1 ? (
        <Rect x={left} y={14} width={w} height={4} rx={1} fill="#f7ebcd" />
      ) : (
        <Text x={0} y={y(base) + 4} fontSize={11} fill={c.muted}>
          {base}fr
        </Text>
      )}
      {Array.from({ length: rows }, (_, i) => {
        const fret = base + i,
          at = 17 + ((i + 1) * 80) / rows;
        return (
          <G key={i}>
            <Line
              x1={left}
              x2={left + w}
              y1={at}
              y2={at}
              stroke="#bcaa9a"
              strokeWidth={1.5}
            />
            {(fret % 12 === 0
              ? [-16, 16]
              : [3, 5, 7, 9].includes(fret % 12)
                ? [0]
                : []
            ).map((dx) => (
              <Circle
                key={dx}
                cx={left + w / 2 + dx}
                cy={y(fret)}
                r={3.2}
                fill="#ede8d5"
              />
            ))}
          </G>
        );
      })}
      {strings.map((held, i) => (
        <G key={i}>
          <Line
            x1={x(i)}
            x2={x(i)}
            y1={17}
            y2={97}
            stroke="#d8cab5"
            strokeWidth={0.75 + i * 0.22}
          />
          <Text
            x={x(i)}
            y={111}
            textAnchor="middle"
            fontSize={11}
            fill={c.muted}
          >
            {notes[open[i] % 12]}
          </Text>
          {held === null ? (
            <Text
              x={x(i)}
              y={11}
              fontSize={13}
              textAnchor="middle"
              fill={c.muted}
            >
              ×
            </Text>
          ) : held[0] === 0 ? (
            <Circle cx={x(i)} cy={7} r={3.5} stroke={c.primary} fill="none" />
          ) : null}
        </G>
      ))}
      {barre && finger(...barre, 1)}
      {strings.map((h, i) =>
        h && h[0] > 0 && !(barre && h[0] === barre[0] && h[1] === 1) ? (
          <G key={i}>{finger(h[0], i, i, h[1])}</G>
        ) : null,
      )}
    </Svg>
  );
}
export function Chords({
  chords,
  bar: current,
  onBar,
}: {
  chords: Chord[];
  bar: number;
  onBar: (n: number) => void;
}) {
  if (!chords.length)
    return (
      <Txt role="footnote" color={c.muted} style={{ padding: 12 }}>
        No chords detected in these parts.
      </Txt>
    );
  return (
    <FlatList
      horizontal
      style={{ flexGrow: 0, flexShrink: 0 }}
      contentContainerStyle={{
        paddingHorizontal: 12,
        paddingBottom: 8,
        gap: 12,
      }}
      data={chords}
      initialNumToRender={5}
      windowSize={3}
      renderItem={({ item: { bar, name, shape } }) => (
        <Pressable
          accessibilityRole="button"
          onPress={() => onBar(bar)}
          accessible
          accessibilityLabel={[
            "Bar " + bar,
            name,
            shape?.strings
              .slice()
              .reverse()
              .map((h) => (h ? h[0] || "open" : "mute"))
              .join(", "),
          ]
            .filter(Boolean)
            .join(", ")}
          style={{
            alignItems: "center",
            gap: 3,
            minWidth: 44,
            minHeight: 44,
            borderBottomWidth: 2,
            borderBottomColor: current === bar ? c.emerald : "transparent",
          }}
        >
          <Txt role="headline" weight="bold">
            <Txt role="caption" color={c.muted}>
              {bar}{" "}
            </Txt>
            {name}
          </Txt>
          {shape && <Neck shape={shape} />}
        </Pressable>
      )}
    />
  );
}
