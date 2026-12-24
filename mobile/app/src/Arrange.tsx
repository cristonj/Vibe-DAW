import { Inserts } from "./Inserts";
import { supports } from "./connect";
import { useReducedMotion } from "./Shimmer";
import { instrument } from "./icons";
import { feel, Bevel, edge } from "./Hardware";
import React, {
  memo,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import {
  Animated,
  Easing,
  Platform,
  type GestureResponderEvent,
  Pressable,
  ScrollView,
  View,
  useWindowDimensions,
} from "react-native";
import { barBeat, beatTime, musicalPosition, timeline } from "./motion";
import { clipLabel, trackLabel } from "./spoken";
import { anchorScroll, headInView, laneWidth } from "./view";
import type { Signal } from "./Signal";
import Svg, { Rect, Path } from "react-native-svg";
import {
  visibleRange,
  type Clip,
  type Note,
  type Track,
  type Song,
} from "./state";
import { MASTER } from "./mixQueue";
import { Txt, s } from "./ui";
import { c, tabular } from "./theme";

export function Roll({
  notes,
  from,
  to,
  color,
  height = 80,
  left = from,
  right = to,
}: {
  notes: Note[];
  from: number;
  to: number;
  color: string;
  height?: number;
  left?: number;
  right?: number;
}) {
  const pitches = notes.map((n) => n.pitch);
  const low = Math.min(...pitches),
    high = Math.max(...pitches),
    range = Math.max(high - low, 4);
  const x = (t: number) => (320 * (t - from)) / Math.max(0.001, to - from);
  return (
    <Svg
      width="100%"
      height={height}
      viewBox="0 0 320 80"
      preserveAspectRatio="none"
    >
      {notes.map(
        (n, i) =>
          n.end > left &&
          n.start < right && (
            <Rect
              key={i}
              x={x(n.start)}
              width={Math.max(1, x(n.end) - x(n.start) - 1)}
              y={35 + (((high + low) / 2 - n.pitch) * 60) / range}
              height={height > 40 ? 5 : 9}
              rx={1.5}
              fill={color}
              opacity={0.55 + 0.45 * n.velocity}
            />
          ),
      )}
    </Svg>
  );
}
// Gamma-space interpolation matches editor::shade and the clip renderer.
function tint(from: string, to: string, amount: number) {
  return (
    "#" +
    [1, 3, 5]
      .map((i) =>
        Math.round(
          parseInt(from.slice(i, i + 2), 16) * (1 - amount) +
            parseInt(to.slice(i, i + 2), 16) * amount,
        )
          .toString(16)
          .padStart(2, "0"),
      )
      .join("")
  );
}
function caption(color: string) {
  const [r, g, b] = [1, 3, 5].map(
    (i) => (parseInt(color.slice(i, i + 2), 16) / 255) ** 2.2,
  );
  return 0.3 * r + 0.59 * g + 0.11 * b < 0.19 ? c.foreground : c.onPrimary;
}
function waveform(peaks: number[]) {
  // A hairline keeps silence visible, as the desktop clip renderer does.
  const edge = peaks.map((v, i) => [i + 0.5, Math.max(0.03, v)]);
  const top = edge.map(([x, v]) => x + " " + (1 - v)),
    bottom = edge.reverse().map(([x, v]) => x + " " + (1 + v));
  return (
    "M0 1 L" +
    top.join(" L") +
    " L" +
    peaks.length +
    " 1 L" +
    bottom.join(" L") +
    "Z"
  );
}
export const Lane = memo(function Lane({
  clips,
  color: trackColor,
  muted = false,
  width,
  duration,
  small = false,
  left = 0,
  right = duration,
}: {
  clips: Clip[];
  color: string;
  muted?: boolean;
  width: number;
  duration: number;
  small?: boolean;
  left?: number;
  right?: number;
}) {
  const x = (v: number) => (width * v) / Math.max(duration, 0.001);
  return (
    <View
      pointerEvents="none"
      style={{ height: small ? 32 : row, width, overflow: "hidden" }}
    >
      {clips.map((clip, i) => {
        if (clip.end <= left || clip.start >= right) return null;
        const color = muted ? c.muted : (clip.color ?? trackColor);
        const ink = tint(color, c.foreground, 0.32);
        const w = Math.max(2, x(clip.end - clip.start) - 2);
        return (
          <View
            key={i}
            style={{
              position: "absolute",
              left: x(clip.start),
              width: w,
              top: 3,
              bottom: 3,
              overflow: "hidden",
              borderRadius: 4,
              backgroundColor: tint(c.onPrimary, color, muted ? 0.1 : 0.3),
              borderWidth: 1,
              borderColor: tint(c.onPrimary, color, 0.5),
            }}
          >
            {!small && (
              <Txt
                role="micro"
                weight="bold"
                color={caption(color)}
                numberOfLines={1}
                style={{ height: 16, paddingLeft: 4, backgroundColor: color }}
              >
                {w > 24 ? clip.name : ""}
              </Txt>
            )}
            {!!clip.notes?.length ? (
              <Roll
                notes={clip.notes}
                from={clip.start}
                to={clip.end}
                height={small ? 23 : row - 24}
                left={left}
                right={right}
                color={ink}
              />
            ) : clip.peaks?.length ? (
              <Svg
                width="100%"
                height={small ? 25 : row - 24}
                viewBox={"0 0 " + clip.peaks.length + " 2"}
                preserveAspectRatio="none"
              >
                <Path d={waveform(clip.peaks)} fill={ink} />
              </Svg>
            ) : (
              <View
                style={{
                  marginTop: small ? 10 : 15,
                  marginHorizontal: 4,
                  height: 2,
                  backgroundColor: color,
                  opacity: 0.68,
                }}
              />
            )}
          </View>
        );
      })}
    </View>
  );
});
type Mix = (
  i: number,
  patch: Partial<Pick<Track, "volumeDb" | "pan" | "muted" | "solo">>,
) => void;
type Select = { select: (i: number) => void; mix: Mix; focus?: number };
function Flags({
  track: t,
  i,
  mix,
  compact = false,
}: {
  track: Track;
  i: number;
  mix: Mix;
  compact?: boolean;
}) {
  return (
    <View style={{ flexDirection: "row" }}>
      {(["muted", "solo"] as const).map((field, k) => (
        <Pressable
          key={field}
          accessibilityRole="button"
          accessibilityLabel={(k ? "Solo " : "Mute ") + t.name}
          accessibilityState={{ selected: t[field] }}
          onPress={() => {
            feel("pick");
            mix(i, { [field]: !t[field] });
          }}
          style={({ pressed }) => ({
            width: 44,
            height: 44,
            alignItems: "center",
            justifyContent: "center",
            opacity: pressed ? 0.65 : 1,
          })}
        >
          <View
            style={{
              width: compact ? 30 : 38,
              height: compact ? 24 : 28,
              alignItems: "center",
              justifyContent: "center",
              borderRadius: compact ? 5 : 6,
              boxShadow: edge,
              backgroundColor: t[field]
                ? k
                  ? "#1f4a4c"
                  : "#4b3d33"
                : c.subtle,
            }}
          >
            <Bevel />
            <Txt
              role="micro"
              weight="bold"
              color={t[field] ? (k ? c.emerald : c.warning) : c.muted}
            >
              {k ? "S" : "M"}
            </Txt>
          </View>
        </Pressable>
      ))}
    </View>
  );
}
const label = 126,
  row = 68;
export function Arrange({
  song,
  time,
  seek,
  focus,
  select,
  mix,
  piano,
  playing,
  follow,
  setFollow,
  loop,
}: Select & {
  /** The part that repeats, in seconds. */
  loop?: { from: number; to: number };
  playing: boolean;
  follow: boolean;
  setFollow: (on: boolean) => void;
  piano: (track: number, clip: number) => void;
  song: Song;
  time: number;
  seek: (t: number) => void;
}) {
  const { width } = useWindowDimensions();
  const visible = Math.max(120, width - label);
  const [zoom, setZoom] = useState(1);
  const length = laneWidth(visible, song.duration, zoom);
  const { x, seconds, bars } = React.useMemo(
    () => timeline(song, length),
    [song, length],
  );
  // Sections get their own strip above the bar numbers.
  const strip = song.sections.length ? 25 : 0,
    ruler = Math.max(44, strip + 25);
  const [tall, measure] = useState(0);
  const [scrollX, moveX] = useState(0),
    [scrollY, moveY] = useState(0);
  const [left, right] = visibleRange(scrollX, visible);
  const [top, bottom] = visibleRange(scrollY, tall || 400);
  const visibleTrack = React.useCallback(
    (i: number) => (i + 1) * row + ruler > top && i * row + ruler < bottom,
    [top, bottom, ruler],
  );
  const vertical = useRef<React.ComponentRef<typeof ScrollView>>(null),
    horizontal = useRef<React.ComponentRef<typeof ScrollView>>(null);
  const offset = useRef(0),
    labels = useRef<React.ComponentRef<typeof View>>(null),
    laneLeft = useRef(label);
  const pinch = useRef<{
    distance: number;
    zoom: number;
    length: number;
    scroll: number;
    x: number;
  } | null>(null);
  const anchor = useRef<number | null>(null);
  const [pinching, hold] = useState(false);
  // Scroll in the same update as the new width, so nothing slides away.
  useLayoutEffect(() => {
    if (anchor.current === null) return;
    offset.current = anchor.current;
    horizontal.current?.scrollTo({ x: anchor.current, animated: false });
    anchor.current = null;
  }, [length]);
  function letGo(touches: number) {
    if (touches > 1 || !pinch.current) return;
    pinch.current = null;
    hold(false);
  }
  // Someone scrolled away from the playhead. Follow itself stays on.
  const [away, leave] = useState(false),
    dragging = useRef(false);
  const following = follow && !away;
  useEffect(() => {
    if (focus != null)
      vertical.current?.scrollTo({
        y: Math.max(0, focus - 4) * row,
        animated: false,
      });
  }, [focus]);
  const names = React.useMemo(
    () =>
      song.tracks.map((t, i) =>
        !visibleTrack(i) ? (
          <View key={i} style={{ height: row }} />
        ) : (
          <View
            key={i}
            style={{
              height: row,
              paddingLeft: 8,
              paddingRight: 5,
              justifyContent: "center",
              borderLeftColor: t.color,
              borderLeftWidth: 3,
              borderRightWidth: 1,
              borderRightColor: c.border,
              borderBottomWidth: 1,
              borderBottomColor: "#0e0e0e",
              backgroundColor: i === focus ? t.color + "26" : c.screen,
            }}
          >
            <Pressable
              accessibilityRole="button"
              accessibilityLabel={trackLabel(t.name, t.clips.length)}
              accessibilityState={{ selected: i === focus }}
              style={{ flexDirection: "row", alignItems: "center", gap: 5 }}
              onPress={() => select(i)}
              hitSlop={{ top: 6, right: 4, left: 4, bottom: 2 }}
            >
              {React.createElement(
                instrument(t.sound ?? (t.kind === "audio" ? t.kind : t.name)),
                { size: 17, strokeWidth: 2.2, color: c.foreground },
              )}
              <Txt
                style={{ flexShrink: 1 }}
                numberOfLines={1}
                weight="bold"
                role="caption"
                color={i === focus ? t.color : c.foreground}
              >
                {t.name}
              </Txt>
            </Pressable>
            <View
              style={{
                flexDirection: "row",
                alignItems: "center",
                justifyContent: "space-between",
                // Line the drawn buttons up with the name above them.
                marginLeft: -7,
              }}
            >
              <Flags track={t} mix={mix} i={i} compact />
              <Txt
                role="micro"
                color={c.muted}
                style={tabular}
                numberOfLines={1}
              >
                {t.volumeDb <= -59 ? "-∞" : t.volumeDb.toFixed(1)}
              </Txt>
            </View>
          </View>
        ),
      ),
    [song, focus, mix, select, visibleTrack],
  );
  const grid = React.useMemo(
    () => (
      <>
        <View
          style={{
            height: ruler,
            backgroundColor: "#1d1d1d",
            borderBottomWidth: 1,
            borderBottomColor: c.border,
          }}
        >
          {song.sections.map(
            (section, i) =>
              x(section.start) < right &&
              x(song.sections[i + 1]?.start ?? song.duration) > left &&
              x(song.sections[i + 1]?.start ?? song.duration) -
                x(section.start) >=
                12 && (
                <Txt
                  key={i}
                  role="micro"
                  numberOfLines={1}
                  weight="bold"
                  style={{
                    position: "absolute",
                    left: x(section.start),
                    top: 3,
                    paddingLeft: 4,
                    borderLeftWidth: 2,
                    color: c.warning,
                    borderColor: c.warning,
                    backgroundColor: "#2e2e2e",
                    width: Math.max(
                      0,
                      x(song.sections[i + 1]?.start ?? song.duration) -
                        x(section.start) -
                        1,
                    ),
                    lineHeight: 20,
                  }}
                >
                  {section.text}
                </Txt>
              ),
          )}
        </View>
        {bars.map(
          (b) =>
            b.x >= left - 36 &&
            b.x < right && (
              <View
                key={b.number}
                style={{
                  position: "absolute",
                  left: b.x,
                  top: strip,
                  bottom: 0,
                  borderLeftWidth: 1,
                  borderColor: "#383838",
                }}
              >
                <Txt
                  role="micro"
                  color="#c4c4c4"
                  style={{ paddingLeft: 9, lineHeight: 23 }}
                >
                  {b.number}
                </Txt>
              </View>
            ),
        )}
        {song.tracks.map((t, i) => (
          <View
            key={i}
            style={{
              backgroundColor: i === focus ? t.color + "19" : "transparent",
              height: row,
              borderBottomWidth: 1,
              borderColor: "#0a0a0a",
            }}
          >
            {visibleTrack(i) && (
              <Lane
                left={seconds(left)}
                right={seconds(right)}
                clips={t.clips}
                muted={t.muted}
                width={length}
                duration={song.duration}
                color={t.color}
              />
            )}
          </View>
        ))}
      </>
    ),
    [
      song,
      focus,
      visibleTrack,
      left,
      right,
      ruler,
      x,
      seconds,
      bars,
      strip,
      length,
    ],
  );
  // The lanes are one picture, so screen readers get each clip here.
  const spoken = React.useMemo(
    () =>
      song.tracks.flatMap((t, i) =>
        visibleTrack(i)
          ? t.clips.map(
              (clip, k) =>
                x(clip.end) > left &&
                x(clip.start) < right && (
                  <View
                    key={i + ":" + k}
                    pointerEvents="none"
                    accessible
                    accessibilityRole="button"
                    accessibilityLabel={clipLabel(
                      clip.name,
                      t.name,
                      musicalPosition(song, clip.start + 1e-3).bar,
                      musicalPosition(
                        song,
                        Math.max(clip.start, clip.end - 1e-3),
                      ).bar,
                    )}
                    accessibilityActions={[
                      { name: "activate", label: "Go to this clip" },
                      ...(t.kind === "midi"
                        ? [{ name: "notes", label: "Edit notes" }]
                        : []),
                    ]}
                    onAccessibilityAction={(e) => {
                      select(i);
                      if (e.nativeEvent.actionName === "notes") piano(i, k);
                      else seek(clip.start);
                    }}
                    style={{
                      position: "absolute",
                      left: x(clip.start),
                      width: Math.max(1, x(clip.end) - x(clip.start)),
                      top: ruler + i * row,
                      height: row,
                    }}
                  />
                ),
            )
          : [],
      ),
    [song, visibleTrack, x, left, right, ruler, select, piano, seek],
  );
  const head = x(time),
    bar = musicalPosition(song, time + 1e-6).bar;
  const reduced = useReducedMotion();
  const cursor = useRef(new Animated.Value(head)).current;
  const previous = useRef(head);
  useEffect(() => {
    const delta = head - previous.current;
    previous.current = head;
    if (reduced || delta <= 0 || delta > 12) {
      cursor.setValue(head);
      return;
    }
    const move = Animated.timing(cursor, {
      toValue: head,
      duration: 48,
      easing: Easing.linear,
      useNativeDriver: Platform.OS !== "web",
      isInteraction: false,
    });
    move.start();
    return () => move.stop();
  }, [head, reduced, cursor]);
  useEffect(() => {
    if (playing) leave(false);
  }, [playing]);
  useEffect(() => {
    if (away && !dragging.current && headInView(head, offset.current, visible))
      leave(false);
  }, [away, head, visible]);
  useEffect(() => {
    if (!following || pinch.current) return;
    if (head > offset.current + visible || head < offset.current - 2)
      horizontal.current?.scrollTo({
        x: Math.max(0, head - visible * 0.2),
        animated: false,
      });
  }, [head, visible, following]);
  return (
    <ScrollView
      ref={vertical}
      scrollEventThrottle={32}
      onScroll={(e) =>
        moveY(
          Math.floor(e.nativeEvent.contentOffset.y / ((tall || 400) / 2)) *
            ((tall || 400) / 2),
        )
      }
      style={s.fill}
      onLayout={(e) => measure(e.nativeEvent.layout.height)}
    >
      <View
        style={{
          flexDirection: "row",
          backgroundColor: c.screen,
          minHeight: tall,
        }}
      >
        <View
          ref={labels}
          onLayout={() =>
            labels.current?.measureInWindow((x, _, w) => {
              laneLeft.current = x + w;
            })
          }
          style={{ width: label, backgroundColor: c.screen }}
        >
          <Pressable
            accessibilityRole="switch"
            accessibilityState={{ checked: following }}
            accessibilityLabel="Follow playhead"
            onPress={() => {
              setFollow(!following);
              leave(false);
            }}
            style={{
              height: ruler,
              flexDirection: "row",
              gap: 6,
              alignItems: "center",
              justifyContent: "center",
              backgroundColor: "#1d1d1d",
              borderBottomWidth: 1,
              borderBottomColor: c.border,
              borderRightWidth: 1,
              borderRightColor: c.border,
            }}
          >
            <View
              style={{
                width: 22,
                height: 13,
                borderRadius: 8,
                padding: 2,
                backgroundColor: following ? c.emerald : c.border,
                alignItems: following ? "flex-end" : "flex-start",
              }}
            >
              <View
                style={{
                  width: 9,
                  height: 9,
                  borderRadius: 5,
                  backgroundColor: following ? c.foreground : c.muted,
                }}
              />
            </View>
            <Txt
              role="caption"
              weight="medium"
              color={following ? c.foreground : c.muted}
            >
              Follow
            </Txt>
          </Pressable>
          {names}
        </View>
        <ScrollView
          ref={horizontal}
          horizontal
          nestedScrollEnabled
          scrollEventThrottle={32}
          scrollEnabled={!pinching}
          onScrollBeginDrag={() => {
            if (pinch.current) return;
            dragging.current = true;
            leave(true);
          }}
          onScrollEndDrag={() => {
            dragging.current = false;
          }}
          onMomentumScrollBegin={() => {
            dragging.current = true;
          }}
          onMomentumScrollEnd={() => {
            dragging.current = false;
          }}
          onScroll={(e) => {
            offset.current = e.nativeEvent.contentOffset.x;
            moveX((Math.floor((offset.current * 2) / visible) * visible) / 2);
          }}
        >
          {/* On a child: the web scroller drops moves while it is locked. */}
          <View
            onTouchStart={(e) => {
              const [a, b] = e.nativeEvent.touches;
              if (!b) return;
              pinch.current = {
                distance: Math.max(1, Math.abs(a.pageX - b.pageX)),
                zoom,
                length,
                scroll: offset.current,
                x: (a.pageX + b.pageX) / 2 - laneLeft.current,
              };
              hold(true);
            }}
            onTouchEnd={(e) => letGo(e.nativeEvent.touches.length)}
            onTouchCancel={() => letGo(0)}
            onTouchMove={(e) => {
              const [a, b] = e.nativeEvent.touches,
                start = pinch.current;
              if (!b || !start) return;
              const next = Math.min(
                6,
                Math.max(
                  0.25,
                  (start.zoom * Math.abs(a.pageX - b.pageX)) / start.distance,
                ),
              );
              const wide = laneWidth(visible, song.duration, next);
              if (wide === length) return;
              anchor.current = anchorScroll(
                start.x,
                start.length,
                wide,
                start.scroll,
                (a.pageX + b.pageX) / 2 - laneLeft.current,
                visible,
              );
              setZoom(next);
            }}
          >
            <Pressable
              accessibilityRole="adjustable"
              accessibilityLabel="Playhead"
              accessibilityValue={{ text: "Bar " + bar }}
              accessibilityActions={[
                { name: "increment" },
                { name: "decrement" },
              ]}
              onAccessibilityAction={(e) =>
                seek(
                  beatTime(
                    song,
                    barBeat(
                      song,
                      Math.max(
                        1,
                        bar +
                          (e.nativeEvent.actionName === "increment" ? 1 : -1),
                      ),
                    ),
                  ),
                )
              }
              onPress={(e) => {
                const at = seconds(e.nativeEvent.locationX),
                  i = Math.floor((e.nativeEvent.locationY - ruler) / row);
                if (song.tracks[i]) select(i);
                seek(at);
              }}
              onLongPress={(e) => {
                const at = seconds(e.nativeEvent.locationX),
                  i = Math.floor((e.nativeEvent.locationY - ruler) / row);
                const t = song.tracks[i];
                if (t?.kind !== "midi") return;
                const clip = t.clips.findIndex(
                  (v) => v.start <= at && v.end > at,
                );
                if (clip >= 0) {
                  select(i);
                  piano(i, clip);
                }
              }}
              style={{ width: length, minHeight: tall, overflow: "hidden" }}
            >
              <View pointerEvents="none" style={{ minHeight: tall }}>
                {grid}
                {loop && (
                  <View
                    style={{
                      position: "absolute",
                      left: x(loop.from),
                      width: x(loop.to) - x(loop.from),
                      top: strip,
                      bottom: 0,
                      backgroundColor: "#ffffff12",
                      borderTopWidth: 3,
                      borderColor: c.foreground,
                    }}
                  />
                )}
                <Animated.View
                  style={{
                    position: "absolute",
                    top: strip,
                    bottom: 0,
                    width: 1.5,
                    left: 0,
                    transform: [{ translateX: cursor }],
                    backgroundColor: "#fff",
                  }}
                >
                  <Svg width={12} height={9} style={{ left: -5 }}>
                    <Path d="M0 0 H12 L6 9Z" fill="white" />
                  </Svg>
                </Animated.View>
              </View>
            </Pressable>
            {spoken}
          </View>
        </ScrollView>
      </View>
      {song.truncated && (
        <Txt role="caption" color={c.muted} style={{ padding: 12 }}>
          Showing the first 2,000 notes
        </Txt>
      )}
    </ScrollView>
  );
}
function Slider({
  track: t,
  i,
  mix,
  pan = false,
  compact = false,
}: {
  track: Track;
  i: number;
  mix: Mix;
  pan?: boolean;
  compact?: boolean;
}) {
  const [v, draft] = useState<number>();
  const size = useRef(0),
    last = useRef<number | undefined>(undefined);
  const value = v ?? (pan ? t.pan : t.volumeDb);
  const pct = pan
    ? (1 + value) / 2
    : 1 - Math.sqrt(Math.max(0, (60 + value) / 72));
  function change(e: GestureResponderEvent) {
    if (!size.current) return;
    const pos = pan ? e.nativeEvent.locationX : e.nativeEvent.locationY;
    const ratio = Math.min(
      1,
      Math.max(0, (pos - 9) / Math.max(1, size.current - 18)),
    );
    const n = pan
      ? Math.round((2 * ratio - 1) * 100) / 100
      : Math.round((72 * (1 - ratio) ** 2 - 60) * 10) / 10;
    last.current = pan && Math.abs(n) < 0.06 ? 0 : n;
    draft(last.current);
  }
  function commit(n: number) {
    feel("pick");
    mix(i, pan ? { pan: n } : { volumeDb: n });
  }
  const label = pan
    ? value === 0
      ? "Center"
      : Math.round(Math.abs(value) * 100) + (value < 0 ? " L" : " R")
    : value.toFixed(1) + " dB";
  return (
    <>
      <View
        style={
          pan
            ? { width: 65, height: compact ? 26 : 45 }
            : { width: 64, flex: 1, minHeight: 38 }
        }
        onLayout={(e) =>
          (size.current = pan
            ? e.nativeEvent.layout.width
            : e.nativeEvent.layout.height)
        }
        accessibilityRole="adjustable"
        accessibilityLabel={t.name + (pan ? " pan" : " volume")}
        accessibilityValue={{ text: label }}
        accessibilityActions={[{ name: "increment" }, { name: "decrement" }]}
        onAccessibilityAction={(e) =>
          commit(
            Math.min(
              pan ? 1 : 12,
              Math.max(
                pan ? -1 : -60,
                value +
                  (e.nativeEvent.actionName === "increment" ? 1 : -1) *
                    (pan ? 0.05 : 1),
              ),
            ),
          )
        }
        onStartShouldSetResponder={() => true}
        onResponderGrant={change}
        onResponderMove={change}
        onResponderTerminationRequest={() => false}
        onResponderTerminate={() => {
          draft(undefined);
          last.current = undefined;
        }}
        onResponderRelease={() => {
          if (last.current != null) commit(last.current);
          draft(undefined);
          last.current = undefined;
        }}
      >
        <View
          pointerEvents="none"
          style={{
            position: "absolute",
            top: 9,
            bottom: 9,
            left: 9,
            right: 9,
            justifyContent: "space-between",
          }}
        >
          {pan ? (
            <View
              style={{
                position: "absolute",
                height: 5,
                left: 0,
                right: 0,
                top: "50%",
                marginTop: -2,
                borderRadius: 2,
                backgroundColor: "#090909",
              }}
            />
          ) : (
            <>
              {Array.from({ length: compact ? 7 : 23 }, (_, n) => (
                <View
                  key={n}
                  style={{
                    height: 1,
                    width: n % 3 ? 26 : 40,
                    alignSelf: "center",
                    backgroundColor: "#464646",
                  }}
                />
              ))}
              <View
                style={{
                  position: "absolute",
                  left: 20,
                  width: 6,
                  top: 0,
                  bottom: 0,
                  borderRadius: 3,
                  backgroundColor: "#090909",
                }}
              />
              <View
                style={{
                  position: "absolute",
                  left: 22,
                  width: 2,
                  top: (pct * 100 + "%") as `${number}%`,
                  bottom: 0,
                  backgroundColor: t.color,
                }}
              />
            </>
          )}
          <View
            style={{
              position: "absolute",
              left: pan ? ((pct * 100 + "%") as `${number}%`) : 7,
              top: pan ? "50%" : ((pct * 100 + "%") as `${number}%`),
              marginLeft: pan ? -6 : 0,
              marginTop: -9,
              width: pan ? 12 : 32,
              height: 18,
              backgroundColor: "#a9a9a9",
              borderTopWidth: 2,
              borderTopColor: "#cecece",
              borderRadius: 4,
              borderBottomWidth: 3,
              borderBottomColor: "#5a5a5a",
              alignItems: "center",
              justifyContent: "center",
            }}
          >
            <View
              style={{
                width: pan ? 2 : 30,
                height: pan ? 13 : 2,
                backgroundColor: "#181818",
              }}
            />
            <View
              style={{
                position: "absolute",
                backgroundColor: t.color,
                width: pan ? 1 : 30,
                height: pan ? 13 : 1,
              }}
            />
          </View>
        </View>
      </View>
      {(!pan || !compact || v !== undefined) && (
        <Txt
          role="micro"
          color={v === undefined ? c.foreground : t.color}
          style={tabular}
        >
          {label}
        </Txt>
      )}
    </>
  );
}
/** The song's output: its meter, and its level when the computer allows it. */
function Master({
  signal,
  level,
  mix,
}: {
  signal: Signal;
  level?: number;
  mix: Mix;
}) {
  const peak = React.useSyncExternalStore(
    signal.subscribe,
    signal.read,
    signal.read,
  );
  const db = peak ? 20 * Math.log10(peak) : -Infinity;
  const [draft, move] = useState<number>();
  const width = useRef(1),
    last = useRef<number | undefined>(undefined);
  const value = draft ?? level;
  const set = (at: number) => {
    const ratio = Math.min(1, Math.max(0, at / width.current));
    // The same curve as the track faders, and zero is easy to hit.
    const db = Math.round((72 * ratio ** 2 - 60) * 10) / 10;
    move((last.current = Math.abs(db) < 0.4 ? 0 : db));
  };
  const pct = (db: number) =>
    (Math.sqrt(Math.max(0, (60 + db) / 72)) * 100 + "%") as `${number}%`;
  const text = (db: number) => (db <= -59.9 ? "-∞" : db.toFixed(1)) + " dB";
  if (value !== undefined && supports("master"))
    return (
      <View style={[s.row, { paddingHorizontal: 12, height: 44, gap: 10 }]}>
        <Txt role="micro" weight="bold">
          Master
        </Txt>
        <View
          accessible
          accessibilityRole="adjustable"
          accessibilityLabel="Master volume"
          accessibilityValue={{ text: text(value) }}
          accessibilityActions={[{ name: "increment" }, { name: "decrement" }]}
          onAccessibilityAction={(e) =>
            mix(MASTER, {
              volumeDb: Math.min(
                12,
                Math.max(
                  -60,
                  value + (e.nativeEvent.actionName === "increment" ? 1 : -1),
                ),
              ),
            })
          }
          onLayout={(e) =>
            (width.current = Math.max(1, e.nativeEvent.layout.width))
          }
          onStartShouldSetResponder={() => true}
          onResponderGrant={(e) => set(e.nativeEvent.locationX)}
          onResponderMove={(e) => set(e.nativeEvent.locationX)}
          onResponderTerminationRequest={() => false}
          onResponderTerminate={() => move((last.current = undefined))}
          onResponderRelease={() => {
            if (last.current !== undefined) {
              feel("pick");
              mix(MASTER, { volumeDb: last.current });
            }
            move((last.current = undefined));
          }}
          style={{ flex: 1, height: 44, justifyContent: "center" }}
        >
          <View pointerEvents="none">
            <View
              style={{
                height: 8,
                borderRadius: 4,
                backgroundColor: "#090909",
                overflow: "hidden",
              }}
            >
              <View
                style={{
                  height: 8,
                  width: pct(Math.min(12, db)),
                  backgroundColor: db > -1 ? c.warning : c.emerald,
                }}
              />
            </View>
            <View
              style={{
                position: "absolute",
                left: pct(value),
                marginLeft: -7,
                top: -8,
                width: 14,
                height: 24,
                borderRadius: 4,
                backgroundColor: "#a9a9a9",
                borderTopWidth: 2,
                borderTopColor: "#cecece",
                borderBottomWidth: 3,
                borderBottomColor: "#5a5a5a",
                alignItems: "center",
                justifyContent: "center",
              }}
            >
              <View
                style={{ width: 2, height: 15, backgroundColor: "#181818" }}
              />
            </View>
          </View>
        </View>
        <Txt
          role="micro"
          style={[tabular, { minWidth: 54, textAlign: "right" }]}
        >
          {text(value)}
        </Txt>
      </View>
    );
  return (
    <View style={[s.row, { paddingHorizontal: 12, height: 25 }]}>
      <Txt role="micro" weight="bold">
        Master
      </Txt>
      <Txt role="micro" color={c.muted} style={[tabular, { width: 74 }]}>
        {db > -60 ? db.toFixed(1) : "—"} dBFS
      </Txt>
      <View
        style={{
          flex: 1,
          height: 5,
          backgroundColor: c.border,
          borderRadius: 3,
        }}
      >
        <View
          style={{
            height: 5,
            width: (Math.max(0, 1 + db / 60) * 100 + "%") as `${number}%`,
            backgroundColor: db > -1 ? c.warning : c.emerald,
          }}
        />
      </View>
    </View>
  );
}
export const Mixer = memo(function Mixer({
  song,
  signal,
  focus,
  select,
  mix,
  compact = false,
  inset = 0,
  save,
}: Select & {
  save?: (edit: import("./state").SongEdit) => Promise<void>;
  song: Song;
  signal: Signal;
  /** Space below for the home indicator, painted as part of the mixer. */
  inset?: number;
  compact?: boolean;
}) {
  const scroll = useRef<React.ComponentRef<typeof ScrollView>>(null);
  const { width } = useWindowDimensions();
  // A few strips share the width. More scroll.
  const strip = Math.min(
    120,
    Math.max(
      compact ? 96 : 112,
      (width - 12) / Math.max(1, song.tracks.length) - 4,
    ),
  );
  useEffect(() => {
    if (focus != null && focus >= 0)
      scroll.current?.scrollTo({
        x: Math.max(0, focus - 2) * (strip + 4),
        animated: false,
      });
  }, [focus, strip]);
  const [offset, move] = useState(0);
  const [left, right] = visibleRange(offset, width);
  if (!song.tracks.length)
    return (
      <Txt color={c.muted} style={{ padding: 20 }}>
        Add a MIDI track in Arrange to start mixing.
      </Txt>
    );
  return (
    <View
      style={{
        flex: 1,
        borderTopWidth: 1,
        borderColor: c.border,
        paddingTop: 5,
        paddingBottom: inset,
        backgroundColor: c.sheet,
      }}
    >
      <ScrollView
        horizontal
        ref={scroll}
        scrollEventThrottle={32}
        onScroll={(e) =>
          move(
            (Math.floor((e.nativeEvent.contentOffset.x * 2) / width) * width) /
              2,
          )
        }
        contentContainerStyle={{ paddingHorizontal: 6, gap: 4 }}
        showsHorizontalScrollIndicator={false}
      >
        {song.tracks.map((t, i) =>
          (i + 1) * (strip + 4) < left || i * (strip + 4) > right ? (
            <View key={i} style={{ width: strip }} />
          ) : (
            <View
              key={i}
              style={{
                width: strip,
                paddingVertical: compact ? 3 : 12,
                paddingHorizontal: 3,
                alignItems: "center",
                gap: compact ? 1 : 12,
                borderRadius: 8,
                borderWidth: 1,
                borderTopWidth: 3,
                borderColor:
                  focus === i ? tint(c.card, t.color, 0.54) : c.border,
                borderTopColor: t.color,
                backgroundColor: focus === i ? t.color + "1c" : c.card,
              }}
            >
              <Pressable
                accessibilityRole="button"
                accessibilityLabel={"Select " + t.name}
                accessibilityState={{ selected: focus === i }}
                style={{
                  flexDirection: "row",
                  alignItems: "center",
                  gap: 4,
                  maxWidth: "100%",
                  minHeight: compact ? 24 : 44,
                }}
                onPress={() => select(i)}
              >
                {!compact &&
                  React.createElement(
                    instrument(
                      t.sound ?? (t.kind === "audio" ? t.kind : t.name),
                    ),
                    { size: 18, color: t.color },
                  )}
                <Txt
                  style={{ flexShrink: 1 }}
                  numberOfLines={1}
                  role="caption"
                  weight="bold"
                  color={focus === i ? t.color : c.foreground}
                >
                  {t.name}
                </Txt>
              </Pressable>
              {!compact &&
                save &&
                supports("inserts") &&
                !!t.effects?.length && (
                  <Inserts
                    save={save}
                    name={t.name}
                    effects={t.effects}
                    track={i}
                  />
                )}
              <Slider pan track={t} i={i} mix={mix} compact={compact} />
              <Slider track={t} i={i} mix={mix} compact={compact} />
              <Flags track={t} i={i} mix={mix} />
            </View>
          ),
        )}
      </ScrollView>
      <Master signal={signal} level={song.masterDb} mix={mix} />
    </View>
  );
});
