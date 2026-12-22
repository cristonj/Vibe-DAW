import React, { useEffect, useRef, useState } from "react";
import { ActivityIndicator, Platform, Pressable, View } from "react-native";
import {
  setAudioModeAsync,
  useAudioPlayer,
  useAudioPlayerStatus,
} from "expo-audio";
import Svg, { Polyline, Rect } from "react-native-svg";
import { call, demo } from "./connect";
import { Lane, Roll } from "./Arrange";
import { Txt, explain, s } from "./ui";
import { c, tabular } from "./theme";
import type { Part } from "./state";
import ScoreView from "./score/ScoreView";

type Context = {
  id: string;
  revision: string;
  duration: number;
  thread: string | null;
  jump: (track: number) => void;
};
type Props = { context: Context; proposal?: string };
type Kind<K> = Extract<Part, { kind: K }>;
const card = {
  padding: 10,
  gap: 6,
  backgroundColor: "#171a24",
  borderRadius: 10,
  overflow: "hidden",
} as const;
const seconds = (n: number) =>
  Math.floor(n / 60) + ":" + String(Math.floor(n % 60)).padStart(2, "0");

function Chart({ part: p }: { part: Kind<"chart"> }) {
  const values = p.values,
    all = [...values, ...(p.before ?? []), 0];
  const lo = Math.min(...all),
    hi = Math.max(...all);
  const y = (v: number) => 5 + (70 * (hi - v)) / (hi - lo || 1);
  const step = 300 / Math.max(1, values.length);
  const points = (data: number[]) =>
    data.map((v, i) => [step * (i + 0.5), y(v)].join(",")).join(" ");
  const [selected, select] = useState(0);
  return (
    <View style={card}>
      <View style={s.row}>
        <Txt weight="bold" role="label" style={s.fill}>
          {p.title}
        </Txt>
        <Txt role="caption" color="#8cd3ff">
          {p.labels[selected]}{" "}
          {p.before?.[selected] != null ? p.before[selected] + " → " : ""}
          {values[selected]} {p.unit}
        </Txt>
      </View>
      <View
        onStartShouldSetResponder={() => true}
        onResponderGrant={(e) =>
          select(
            Math.max(
              0,
              Math.min(
                values.length - 1,
                Math.floor(e.nativeEvent.locationX / step),
              ),
            ),
          )
        }
        style={{ width: 300, maxWidth: "100%", alignSelf: "center" }}
      >
        <Svg width="100%" height={80} viewBox="0 0 300 80">
          <Rect y={y(0)} width={300} height={1} fill="#535b73" />
          {p.before && (
            <Polyline
              points={points(p.before)}
              fill="none"
              stroke="#adaaba"
              strokeWidth={2}
            />
          )}
          {p.style === "line" ? (
            <Polyline
              points={points(values)}
              strokeWidth={2}
              stroke="#10c1ff"
              fill="none"
            />
          ) : (
            values.map((v, i) => (
              <Rect
                key={i}
                x={step * (i + 0.15)}
                width={step * 0.7}
                height={Math.max(1, Math.abs(y(v) - y(0)))}
                y={Math.min(y(v), y(0))}
                rx={2}
                fill={i === selected ? "#10c1ff" : "#14649a"}
              />
            ))
          )}
        </Svg>
        {values.length <= 6 && (
          <View style={{ flexDirection: "row" }}>
            {p.labels.map((label, i) => (
              <Txt
                key={i}
                style={{ textAlign: "center", flex: 1 }}
                numberOfLines={1}
                role="micro"
                color="#c5c9d8"
              >
                {label}
              </Txt>
            ))}
          </View>
        )}
      </View>
    </View>
  );
}
function Notes({
  part: p,
  context,
  proposal,
  color,
}: Props & { part: Kind<"notes">; color: string }) {
  const [score, show] = useState(false),
    [xml, set] = useState(""),
    [error, fail] = useState("");
  useEffect(() => {
    if (!score || xml) return;
    let alive = true;
    fail("");
    call<{ musicxml: string }>({
      type: "score",
      id: context.id,
      tracks: [p.track],
      from: p.from,
      to: p.to,
      thread: context.thread,
      proposal,
      version: proposal ? "proposal" : "current",
    })
      .then((r) => {
        if (alive) set(r.musicxml);
      })
      .catch((e) => {
        if (alive) fail(explain(e));
      });
    return () => {
      alive = false;
    };
  }, [score, xml, context.id, context.thread, proposal, p.from, p.to, p.track]);
  return (
    <View style={card}>
      <View style={s.row}>
        <Txt role="label" weight="bold" style={s.fill}>
          {score ? "Sheet music" : "Piano roll"}
        </Txt>
        <Pressable
          accessibilityRole="button"
          hitSlop={8}
          onPress={() => show(!score)}
        >
          <Txt role="label" color={color}>
            {score ? "Piano roll" : "Sheet music"}
          </Txt>
        </Pressable>
      </View>
      {score ? (
        error ? (
          <Txt style={s.error}>{error}</Txt>
        ) : xml ? (
          <View style={{ height: 177 }}>
            <ScoreView musicxml={xml} dark />
          </View>
        ) : (
          <ActivityIndicator />
        )
      ) : (
        <View style={{ backgroundColor: "#0d0f17" }}>
          {[0, 1, 2, 3, 4, 5, 6, 7].map((i) => (
            <View
              key={i}
              style={{
                position: "absolute",
                left: (i * 12.5 + "%") as `${number}%`,
                height: 80,
                width: 1,
                backgroundColor: "#2b3042",
              }}
            />
          ))}
          <Roll {...p} color={color} />
        </View>
      )}
    </View>
  );
}
function Audition({
  part: p,
  context,
  proposal,
}: Props & { part: Kind<"edit" | "audio"> }) {
  const player = useAudioPlayer(null, { updateInterval: 100 }),
    status = useAudioPlayerStatus(player);
  const [loading, wait] = useState(false),
    [error, fail] = useState(""),
    [selected, select] = useState("");
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);
  const end = Math.min(p.to, p.from + 60);
  const choices = proposal
    ? (["current", "proposal"] as const)
    : (["current"] as const);
  async function play(version: "current" | "proposal") {
    if (loading) return;
    player.pause();
    if (selected === version && status.playing) return;
    wait(true);
    fail("");
    select(version);
    try {
      const r = await call<{ path: number | string }>({
        type: "snippet",
        id: context.id,
        revision: context.revision,
        track: p.track,
        thread: context.thread,
        proposal,
        from: p.from,
        to: end,
        version,
      });
      await setAudioModeAsync({ playsInSilentMode: true });
      if (!alive.current) return;
      player.replace(
        Platform.OS !== "web" &&
          typeof r.path === "string" &&
          r.path.startsWith("/")
          ? "file://" + r.path
          : r.path,
      );
      if (demo) player.volume = version === "proposal" ? 0.794 : 1;
      player.play();
    } catch (e) {
      if (alive.current) fail(explain(e));
    } finally {
      if (alive.current) wait(false);
    }
  }
  useEffect(() => {
    if (demo && status.playing && status.currentTime >= end - p.from)
      player.pause();
  }, [status.currentTime, status.playing, end, p.from, player]);
  const length = Math.max(context.duration, p.to, 0.01);
  return (
    <View style={card}>
      <View style={s.row}>
        <Txt role="caption" style={[s.fill, tabular]}>
          {seconds(p.from)} – {seconds(end)}
        </Txt>
        {choices.map((v) => (
          <Pressable
            key={v}
            disabled={loading}
            accessibilityRole="button"
            onPress={() => play(v)}
            style={{
              paddingVertical: 8,
              paddingHorizontal: 9,
              borderRadius: 6,
              backgroundColor: selected === v ? "#364c64" : "#282e3e",
            }}
          >
            <Txt role="caption" weight="bold">
              {selected === v && loading
                ? "Loading…"
                : selected === v && status.playing
                  ? "Pause"
                  : !proposal
                    ? "Play"
                    : v === "current"
                      ? "A · Current"
                      : "B · Edit"}
            </Txt>
          </Pressable>
        ))}
      </View>
      <View
        style={{
          backgroundColor: "#393e4a",
          height: 6,
          overflow: "hidden",
          borderRadius: 3,
        }}
      >
        <View
          style={{
            left: `${(100 * p.from) / length}%`,
            width: `${(100 * (end - p.from)) / length}%`,
            backgroundColor: "#10c1ff",
            height: 6,
          }}
        >
          <View
            style={{
              backgroundColor: "#f0f6ff",
              width: `${Math.min(100, (100 * status.currentTime) / Math.max(0.001, end - p.from))}%`,
              height: 6,
            }}
          />
        </View>
      </View>
      {!!error && <Txt style={s.error}>{error}</Txt>}
    </View>
  );
}
function TrackCard({
  part,
  context,
}: {
  part: Kind<"track">;
  context: Context;
}) {
  const [width, set] = useState(1);
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={"Show " + part.name + " in arrangement"}
      style={card}
      onPress={() => context.jump(part.track)}
    >
      <Txt weight="bold" color={part.color} role="label">
        @{part.name}
      </Txt>
      <View onLayout={(e) => set(e.nativeEvent.layout.width)}>
        <Lane
          clips={part.clips}
          width={width}
          duration={context.duration}
          color={part.color}
          small
        />
      </View>
    </Pressable>
  );
}
export function Parts({ parts, ...props }: Props & { parts?: Part[] }) {
  if (!parts?.length) return null;
  return (
    <View style={{ gap: 6 }}>
      {parts.map((p, i) => {
        switch (p.kind) {
          case "track":
            return <TrackCard key={i} part={p} context={props.context} />;
          case "notes": {
            const t = parts.find(
              (t) => t.kind === "track" && t.track === p.track,
            );
            return (
              <Notes
                key={i}
                part={p}
                {...props}
                color={t?.kind === "track" ? t.color : "#10c1ff"}
              />
            );
          }
          case "chart":
            return <Chart key={i} part={p} />;
          case "audio":
            if (
              parts.some(
                (t) =>
                  t.kind === "edit" && t.track === p.track && t.from === p.from,
              )
            )
              return null;
          case "edit":
            return <Audition key={i} part={p} {...props} />;
          default:
            return null;
        }
      })}
    </View>
  );
}
