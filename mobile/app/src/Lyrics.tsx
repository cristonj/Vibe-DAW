import { Vocal } from "./Voice";
import { supports } from "./connect";
import { lineRamp } from "./lyrics/gradient";
import { Key, feel, Ink, Drift, Bevel } from "./Hardware";
import React, { useEffect, useRef, useState } from "react";
import {
  Animated,
  Settings,
  Modal,
  Platform,
  Pressable,
  ScrollView,
  StyleSheet,
  Switch,
  Text,
  TextInput,
  View,
  useWindowDimensions,
} from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import * as Clipboard from "expo-clipboard";
import type { Song, SongEdit, Line } from "./state";
import Takes from "./Takes";
import { useReducedMotion } from "./Shimmer";
import { c, font } from "./theme";
import {
  cue,
  groups,
  holdWord,
  parse,
  retime,
  rewrite,
  split,
  spread,
  tapWord,
  type Word,
} from "./lyrics/model";
import {
  icons,
  IconSkipBack,
  IconSkipForward,
  IconRepeat,
  IconPlay,
  IconPause,
} from "./icons";

type Props = {
  song: Song;
  time: number;
  playing: boolean;
  toggle: () => void;
  seek: (seconds: number) => void;
  save: (edit: SongEdit) => Promise<void>;
};
import { flatKey, pitchName } from "./midi/model";
const s = StyleSheet.create({
  fill: { flex: 1 },
  row: { flexDirection: "row", alignItems: "center", gap: 7, flexWrap: "wrap" },
  between: {
    flexDirection: "row",
    alignItems: "center",
    justifyContent: "space-between",
    gap: 6,
  },
  body: { padding: 14, gap: 12 },
  glass: {
    borderRadius: 24,
    padding: 6,
    gap: 6,
    alignSelf: "center",
    flexDirection: "row",
    alignItems: "center",
  },
  label: { color: c.muted, fontFamily: font.medium, fontSize: 14 },
  title: { color: c.foreground, fontFamily: font.bold, fontSize: 20 },
  btn: {
    minHeight: 42,
    minWidth: 42,
    paddingHorizontal: 11,
    borderRadius: 14,
    alignItems: "center",
    justifyContent: "center",
    backgroundColor: c.groupedCard,
  },
  input: {
    color: c.foreground,
    fontFamily: font.regular,
    fontSize: 17,
    padding: 12,
    backgroundColor: c.screen,
    borderRadius: 12,
    borderWidth: 1,
    borderColor: c.border,
  },
  card: { backgroundColor: c.card, borderRadius: 18, padding: 14, gap: 10 },
});
function Button({
  label,
  spoken = label,
  on,
  active,
  emphasis = false,
  disabled = false,
}: {
  label: string;
  /** What VoiceOver says when the label alone is not enough. */
  spoken?: string;
  on: () => void;
  active?: boolean;
  emphasis?: boolean;
  disabled?: boolean;
}) {
  const brand = label === "Play";
  const pause = label === "Pause";
  const ink =
    brand || pause ? c.onPrimary : active === false ? c.muted : c.foreground;
  return (
    <Key
      label={spoken}
      disabled={disabled}
      on={on}
      style={s.btn}
      active={active}
      emphasis={emphasis}
      brand={brand}
      tone={pause ? c.primary : undefined}
    >
      {label === "+ Lyric" && <icons.Plus size={19} color={ink} />}
      {label === "‹ Studio" && <icons.ChevronLeft size={19} color={ink} />}
      <Text
        style={[
          s.label,
          {
            fontFamily: font.bold,
            color: ink,
          },
        ]}
      >
        {label.replace(/^[+‹] /, "")}
      </Text>
    </Key>
  );
}
function Step({
  name,
  value,
  step,
  min,
  max,
  on,
  unit = "",
}: {
  name: string;
  value: number;
  step: number;
  min: number;
  max: number;
  on: (v: number) => void;
  unit?: string;
}) {
  return (
    <View style={s.between}>
      <Text style={s.label}>{name}</Text>
      <View style={s.row}>
        <Button
          label="−"
          spoken={"Less " + name.toLowerCase()}
          disabled={value <= min}
          on={() => on(Math.max(min, value - step))}
        />
        <Text
          style={{
            color: c.foreground,
            fontFamily: font.mono,
            minWidth: 60,
            textAlign: "center",
          }}
        >
          {value.toFixed(step < 1 ? 2 : 0)}
          {unit}
        </Text>
        <Button
          label="+"
          spoken={"More " + name.toLowerCase()}
          disabled={value >= max}
          on={() => on(Math.min(max, value + step))}
        />
      </View>
    </View>
  );
}
function stamp(t: number) {
  const cs = Math.round(t * 100);
  return (
    String(Math.floor(cs / 6000)).padStart(2, "0") +
    ":" +
    ((cs % 6000) / 100).toFixed(2).padStart(5, "0")
  );
}
const defaults = {
  size: 36,
  weight: 1,
  lines: 4,
  lead: 0,
  spacing: 1,
  palette: 0,
  say: true,
  timing: true,
  rests: true,
  glow: true,
  motion: true,
  mirror: false,
};
let displayPreferences: typeof defaults =
  Platform.OS === "ios"
    ? { ...defaults, ...Settings.get("vibePrompter") }
    : defaults;
const options = {
  say: "Pronunciation",
  timing: "Syllable timing",
  rests: "Rest markers",
  glow: "Lyric glow",
  motion: "Motion",
  mirror: "Mirror glass",
};
function Stage({
  lines,
  time,
  playing,
  toggle,
  seek,
  song,
  close,
  save,
}: { lines: Line[]; close: () => void } & Props) {
  const [recording, lock] = useState(false);
  const [d, set] = useState(displayPreferences),
    [display, show] = useState(false),
    [loop, repeat] = useState<Line>();
  const { width, height } = useWindowDimensions(),
    safe = useSafeAreaInsets();
  useEffect(() => {
    displayPreferences = d;
    if (Platform.OS === "ios") Settings.set({ vibePrompter: d });
  }, [d]);
  const now = time + d.lead / 1000,
    beat = 60 / song.bpm;
  const { index, rest } = cue(lines, now, beat),
    line = lines[index];
  const reduced = useReducedMotion();
  const ramp = lineRamp(d.palette, d.motion && !reduced ? time : 0);
  const live = ramp(0, 1).at(-1)!.color;
  const [widths, measure] = useState<Record<string, number>>({});
  const lift = useRef(new Animated.Value(0)).current;
  useEffect(() => {
    lift.setValue(d.motion && !reduced ? 12 : 0);
    if (d.motion && !reduced)
      Animated.timing(lift, {
        toValue: 0,
        duration: 220,
        useNativeDriver: true,
      }).start();
    return () => lift.stopAnimation();
  }, [index, d.motion, lift, reduced]);
  useEffect(() => {
    if (loop && playing && time >= loop.end) seek(loop.start);
  }, [loop, playing, time, seek]);
  function jump(t: number) {
    repeat(undefined);
    seek(t);
  }
  const size = Math.min(
    d.size,
    width /
      Math.max(5, ...line.text.split(/\s+/).map((w) => w.length * 0.72 + 1)),
  );
  const gap = Math.max(8, Math.min(42, height * 0.045)) * d.spacing;
  const tokens = groups(line.words.length ? line.words : spread(line).words);
  // Measure with the actual selected font. Use estimated advances only until
  // the first layout pass, and retain widths for this cue alone.
  let advance = 0;
  const spans = tokens.map((g, i) => {
    if (i) advance += size * 0.27;
    return g.map((w, j) => {
      const key = [index, size, d.weight, i, j].join(":");
      const start = advance;
      advance += widths[key] || Math.max(1, w.text.length) * size * 0.55;
      return { key, start, end: advance };
    });
  });
  const controls = [
    {
      name: "Previous line",
      Icon: IconSkipBack,
      on: () => jump(lines[Math.max(0, index - 1)].start),
    },
    {
      name: playing ? "Pause" : "Play",
      Icon: playing ? IconPause : IconPlay,
      on: toggle,
    },
    {
      name: "Next line",
      Icon: IconSkipForward,
      on: () => jump(lines[Math.min(lines.length - 1, index + 1)].start),
    },
    {
      name: "Loop this line",
      Icon: IconRepeat,
      on: () => {
        repeat(loop ? undefined : line);
        if (!loop) seek(line.start);
      },
    },
  ];
  function context(i: number) {
    return lines[i] ? (
      <Text
        numberOfLines={2}
        accessibilityRole="button"
        onPress={() => jump(lines[i].start)}
        style={{
          fontFamily: font.medium,
          textAlign: "center",
          fontSize: size * 0.6,
          color: i === index + 1 ? "#bababa" : "#797979",
        }}
      >
        {lines[i].text}
      </Text>
    ) : null;
  }
  return (
    <Modal
      visible
      supportedOrientations={["portrait", "landscape-left", "landscape-right"]}
      onRequestClose={() => {
        if (!recording) display ? show(false) : close();
      }}
    >
      <View
        style={{
          flex: 1,
          backgroundColor: "#080808",
          paddingTop: safe.top + 4,
          paddingBottom: safe.bottom + 4,
          paddingHorizontal: Math.max(12, safe.left, safe.right),
        }}
      >
        <View style={s.between}>
          <Button label="‹ Studio" disabled={recording} on={close} />
          <Text
            numberOfLines={1}
            style={[s.label, { flex: 1, textAlign: "center" }]}
          >
            {line.singer || song.name}
          </Text>
          <Button
            label={display ? "Done" : "Display"}
            on={() => show(!display)}
          />
        </View>
        {display ? (
          <ScrollView contentContainerStyle={s.body}>
            <Step
              name="Text size"
              value={d.size}
              step={2}
              min={26}
              max={84}
              on={(size) => set({ ...d, size })}
            />
            {[
              ["Regular", "Semibold", "Bold"],
              ["Vibe", "Ocean", "White"],
            ].map((names, k) => (
              <View key={k} style={s.row}>
                {names.map((name, i) => (
                  <Button
                    key={name}
                    label={name}
                    active={(k ? d.palette : d.weight) === i}
                    on={() => set({ ...d, [k ? "palette" : "weight"]: i })}
                  />
                ))}
              </View>
            ))}
            <Step
              name="Lines"
              value={d.lines}
              min={1}
              max={4}
              step={1}
              on={(lines) => set({ ...d, lines })}
            />
            <Step
              name="Lead"
              unit=" ms"
              value={d.lead}
              min={-1000}
              max={1000}
              step={50}
              on={(lead) => set({ ...d, lead })}
            />
            <Step
              name="Spacing"
              value={d.spacing}
              min={0.85}
              max={1.08}
              step={0.05}
              on={(spacing) => set({ ...d, spacing })}
            />
            {(Object.keys(options) as (keyof typeof options)[]).map((k) => (
              <View style={s.between} key={k}>
                <Text style={s.label}>{options[k]}</Text>
                <Switch
                  value={d[k]}
                  onValueChange={(v) => set({ ...d, [k]: v })}
                  trackColor={{ true: c.emerald, false: c.border }}
                  thumbColor={d[k] ? c.foreground : c.muted}
                />
              </View>
            ))}
            <Button label="Reset display" on={() => set(defaults)} />
          </ScrollView>
        ) : (
          <ScrollView
            style={s.fill}
            contentContainerStyle={{
              flexGrow: 1,
              justifyContent: "center",
              paddingVertical: 12,
            }}
          >
            <Animated.View
              style={{
                gap,
                transform: [
                  { scaleX: d.mirror ? -1 : 1 },
                  { translateY: lift },
                ],
              }}
            >
              {d.lines >= 3 && context(index - 1)}
              <View
                style={{
                  ...s.row,
                  justifyContent: "center",
                  columnGap: size * 0.27,
                  rowGap: 12,
                }}
              >
                {tokens.map((g, i) => (
                  <View key={i} style={{ flexDirection: "row" }}>
                    {g.map((w, j) => {
                      const { key, start, end } = spans[i][j];
                      const stops = ramp(start / advance, end / advance);
                      const active = now >= w.start && now < w.end;
                      const color = stops[0].color;
                      const pct =
                        `${100 * Math.max(0, Math.min(1, (now - w.start) / Math.max(0.001, w.end - w.start)))}%` as const;
                      return (
                        <Pressable
                          key={key}
                          onPress={() => jump(w.start)}
                          onLayout={(e) => {
                            const width = e.nativeEvent.layout.width;
                            if (width > 0)
                              measure((prev) =>
                                prev[key] === width
                                  ? prev
                                  : {
                                      ...(Object.keys(prev)[0]?.startsWith(
                                        index + ":",
                                      )
                                        ? prev
                                        : {}),
                                      [key]: width,
                                    },
                              );
                          }}
                        >
                          <Ink
                            stops={stops}
                            text={w.text}
                            style={{
                              fontSize: size,
                              fontFamily: w.stress
                                ? font.bold
                                : [font.regular, font.medium, font.bold][
                                    d.weight
                                  ],
                              opacity: active || !line.words.length ? 1 : 0.86,
                              textShadowColor: d.glow
                                ? color + (active ? "80" : "40")
                                : "transparent",
                              textShadowRadius: d.glow
                                ? Math.min(18, size * 0.32)
                                : 0,
                            }}
                          />
                          {d.timing && (
                            <View
                              style={{
                                height: 2,
                                marginTop: 4,
                                backgroundColor:
                                  now >= w.end ? color : "#393939",
                              }}
                            >
                              {active && (
                                <View
                                  style={{
                                    width: pct,
                                    height: 2,
                                    backgroundColor: color,
                                  }}
                                />
                              )}
                              {active && (
                                <View
                                  style={{
                                    position: "absolute",
                                    left: pct,
                                    top: -2,
                                    marginLeft: -3,
                                    width: 6,
                                    height: 6,
                                    borderRadius: 3,
                                    backgroundColor: "white",
                                  }}
                                />
                              )}
                            </View>
                          )}
                          {d.say && w.say && (
                            <Text
                              style={{
                                textAlign: "center",
                                fontSize: size * 0.43,
                                color: live,
                                marginTop: 6,
                              }}
                            >
                              {w.say}
                            </Text>
                          )}
                        </Pressable>
                      );
                    })}
                  </View>
                ))}
              </View>
              {d.rests && rest > 0 && (
                <View style={[s.row, { justifyContent: "center" }]}>
                  {Array.from({ length: song.meter[0] }, (_, i) => (
                    <View
                      key={i}
                      style={{
                        height: 4,
                        width: 20,
                        borderRadius: 3,
                        backgroundColor:
                          i <= song.meter[0] - 1 - ((rest - 1) % song.meter[0])
                            ? live
                            : "#3e3e3e",
                      }}
                    />
                  ))}
                </View>
              )}
              {d.lines >= 2 && context(index + 1)}
              {d.lines >= 4 && context(index + 2)}
            </Animated.View>
          </ScrollView>
        )}
        <View
          style={[
            s.glass,
            {
              gap: 6,
              paddingVertical: 10,
              flexWrap: "wrap",
              justifyContent: "center",
            },
          ]}
        >
          {controls.map(({ name, Icon, on }, i) => (
            <Key
              key={i}
              label={name}
              on={on}
              active={i === 3 ? !!loop : undefined}
              brand={i === 1 && !playing}
              tone={i === 1 && playing ? c.primary : undefined}
              style={{
                width: width < 370 ? 39 : 46,
                paddingHorizontal: 4,
                minHeight: 41,
              }}
            >
              <Icon size={26} color={i === 1 ? c.onPrimary : c.foreground} />
            </Key>
          ))}
          {Platform.OS === "ios" && (
            <Takes {...{ song, time, playing, toggle, save }} busy={lock} />
          )}
        </View>
      </View>
    </Modal>
  );
}
export default function Lyrics({
  song,
  time,
  playing,
  toggle,
  seek,
  save,
}: Props) {
  const lines = song.lyrics,
    beat = 60 / song.bpm,
    bar = (beat * song.meter[0] * 4) / song.meter[1];
  const [stage, open] = useState(false),
    [edit, select] = useState<number | null>(null),
    [draft, set] = useState<Line>({ start: 0, end: 1, text: "", words: [] });
  const [wi, pick] = useState(0),
    [cut, after] = useState(1),
    [error, fail] = useState(""),
    [busy, saving] = useState(false),
    [bars, count] = useState(2);
  const [tap, tapping] = useState<number | null>(null),
    [offset, nudge] = useState(0),
    [single, choose] = useState(false);
  const touched = useRef(false);
  const held = useRef<number | null>(null),
    history = useRef<Line[]>([]);
  const safe = useSafeAreaInsets();
  const word = draft.words[wi],
    adding = edit === -1;
  const original = useRef<Line | undefined>(undefined);
  function begin(i: number) {
    original.current = lines[i];
    set(
      lines[i] ?? { start: time, end: time + bars * bar, text: "", words: [] },
    );
    select(i);
    pick(0);
    after(1);
    fail("");
    tapping(null);
  }
  async function commit(remove = false) {
    if (busy) return;
    const line = original.current;
    const index = line?.cueId
      ? lines.findIndex((l) => l.cueId === line.cueId)
      : edit;
    if (
      !adding &&
      (index === null ||
        index < 0 ||
        JSON.stringify(lines[index]) !== JSON.stringify(line))
    ) {
      fail(
        "This lyric changed on the computer. Copy your draft before reopening the line.",
      );
      return;
    }
    const next = lines.filter((_, i) => i !== index);
    if (!remove) {
      if (adding)
        next.push(
          ...parse(draft.text, draft.start, bars * bar).map((l) => ({
            ...l,
            singer: draft.singer,
          })),
        );
      else next.push({ ...draft, text: draft.text.trim() });
      if (adding && next.length === lines.length) {
        fail("Enter at least one lyric line.");
        return;
      }
    }
    saving(true);
    fail("");
    try {
      await save({
        kind: "lyrics",
        lines: next.sort((a, b) => a.start - b.start),
      });
      select(null);
    } catch (e) {
      fail(e instanceof Error ? e.message : String(e));
    } finally {
      saving(false);
    }
  }
  function replace(index: number, n: number, ...items: Word[]) {
    const words = draft.words.slice();
    words.splice(index, n, ...items);
    set({ ...draft, words });
    after(1);
  }
  function change(p: Partial<Word>) {
    replace(wi, 1, { ...word, ...p });
  }
  function startTap() {
    history.current = [];
    held.current = null;
    tapping(0);
    if (!draft.words.length) set(spread(draft));
    seek(Math.max(0, draft.start - bar));
    if (!playing) toggle();
  }
  function release() {
    if (tap === null || held.current === null) return;
    const start = held.current;
    held.current = null;
    history.current.push(draft);
    set(holdWord(draft, tap, start, time + offset / 1000));
    tapping(tap + 1);
  }
  // One tap per word, for anyone who can't press and hold.
  function tapNow() {
    if (tap === null || tap > draft.words.length) return;
    feel("pick");
    history.current.push(draft);
    set(tapWord(draft, tap, Math.max(0, time + offset / 1000)));
    tapping(tap + 1);
  }
  const current = lines.length ? cue(lines, time, beat).index : -1;
  return (
    <View style={s.fill}>
      <ScrollView contentContainerStyle={s.body}>
        <View style={s.between}>
          <Text style={s.title}>
            {lines.length} {lines.length === 1 ? "line" : "lines"}
          </Text>
          <View style={s.row}>
            {!!lines.length && (
              <Button label="Prompter" on={() => open(true)} />
            )}
            <Button label="+ Lyric" emphasis on={() => begin(-1)} />
          </View>
        </View>
        {supports("lyrics") && <Vocal song={song} save={save} />}
        {!lines.length && (
          <Text style={s.label}>
            Write or paste lyrics at the playhead, then tap along to time each
            word.
          </Text>
        )}
        {lines.map((l, i) => (
          <View
            key={i}
            style={[
              s.between,
              {
                borderBottomColor: c.border,
                borderBottomWidth: 1,
                paddingVertical: 7,
              },
            ]}
          >
            <Pressable
              accessibilityRole="button"
              accessibilityLabel={"Go to " + stamp(l.start) + ", " + l.text}
              accessibilityState={{ selected: i === current }}
              onPress={() => seek(l.start)}
              style={{ flex: 1, gap: 4, paddingVertical: 6 }}
            >
              <Text style={[s.label, { fontFamily: font.mono, fontSize: 12 }]}>
                {stamp(l.start)} {l.singer}
              </Text>
              <Text
                style={[
                  s.title,
                  {
                    fontSize: 18,
                    color: i === current ? c.emerald : c.foreground,
                  },
                ]}
              >
                {l.text}
              </Text>
            </Pressable>
            <Button
              label="Edit"
              spoken={"Edit " + l.text}
              on={() => begin(i)}
            />
          </View>
        ))}
        {!!lines.length && (
          <View style={s.row}>
            {["Copy text", "Copy LRC"].map((label, i) => (
              <Button
                key={label}
                label={label}
                on={() => {
                  Clipboard.setStringAsync(
                    lines
                      .map(
                        (l) => (i ? "[" + stamp(l.start) + "]" : "") + l.text,
                      )
                      .join("\n"),
                  ).catch((e) => fail(String(e)));
                }}
              />
            ))}
          </View>
        )}
        {edit === null && !!error && (
          <Text style={{ color: c.onDanger }}>{error}</Text>
        )}
      </ScrollView>
      {stage && !!lines.length && (
        <Stage
          {...{ lines, time, playing, toggle, seek, song, save }}
          close={() => open(false)}
        />
      )}
      <Modal
        visible={edit !== null}
        onRequestClose={() => {
          if (!busy) select(null);
        }}
        animationType="slide"
      >
        <View
          style={{
            flex: 1,
            backgroundColor: c.sheet,
            paddingTop: safe.top + 8,
            paddingBottom: safe.bottom,
          }}
        >
          <View style={[s.between, { paddingHorizontal: 12 }]}>
            <Button label="Cancel" disabled={busy} on={() => select(null)} />
            <Text style={s.title}>{adding ? "Write" : "Edit lyric"}</Text>
            <Button
              label={busy ? "Saving…" : "Save"}
              emphasis
              disabled={busy || !draft.text.trim() || tap !== null}
              on={() => commit()}
            />
          </View>
          {!!error && (
            <Text style={{ color: c.onDanger, padding: 12 }}>{error}</Text>
          )}
          <ScrollView
            automaticallyAdjustKeyboardInsets
            keyboardDismissMode="interactive"
            keyboardShouldPersistTaps="handled"
            contentContainerStyle={s.body}
          >
            {tap !== null ? (
              <View style={s.card}>
                <Text style={s.label}>
                  {single
                    ? "Tap as each word starts, then once at the end"
                    : "Hold each word while singing"}{" "}
                  · {stamp(time)}
                </Text>
                <View style={s.row}>
                  {["Hold", "Tap"].map((name, i) => (
                    <Button
                      key={name}
                      label={name}
                      active={single === !!i}
                      on={() => choose(!!i)}
                    />
                  ))}
                </View>
                <Pressable
                  accessibilityRole="button"
                  accessibilityLabel={
                    draft.words[tap]
                      ? "Time " + draft.words[tap].text
                      : single && tap === draft.words.length
                        ? "End the last word"
                        : "Complete"
                  }
                  disabled={
                    single ? tap > draft.words.length : !draft.words[tap]
                  }
                  // VoiceOver sends a press without the touch before it.
                  onPress={() => {
                    if (single && !touched.current) tapNow();
                    touched.current = false;
                  }}
                  onPressIn={() => {
                    if (single) {
                      touched.current = true;
                      tapNow();
                      return;
                    }
                    feel("pick");
                    held.current = Math.max(
                      0,
                      time + offset / 1000,
                      (draft.words[tap - 1]?.start ?? -0.04) + 0.04,
                    );
                  }}
                  onPressOut={single ? undefined : release}
                  style={({ pressed }) => [
                    s.btn,
                    {
                      height: 140,
                      backgroundColor: pressed ? c.border : c.card,
                      overflow: "hidden",
                    },
                  ]}
                >
                  <Drift />
                  <Bevel />
                  <Text style={[s.title, { fontSize: 30, color: "#0e0e0e" }]}>
                    {draft.words[tap]?.text ??
                      (single && tap === draft.words.length
                        ? "End"
                        : "Complete")}
                  </Text>
                </Pressable>
                <Text style={s.label}>
                  {draft.words
                    .slice(tap + 1)
                    .map((w) => w.text)
                    .join(" ")}
                </Text>
                <Step
                  name="Nudge"
                  value={offset}
                  step={10}
                  min={-500}
                  max={500}
                  unit=" ms"
                  on={nudge}
                />
                <View style={s.row}>
                  <Button
                    label="Undo tap"
                    disabled={!tap}
                    on={() => {
                      const prior = history.current.pop();
                      if (prior) {
                        set(prior);
                        tapping(tap - 1);
                      }
                    }}
                  />
                  <Button label={playing ? "Pause" : "Play"} on={toggle} />
                  <Button
                    label="Done"
                    emphasis
                    on={() => {
                      tapping(null);
                      if (playing) toggle();
                    }}
                  />
                </View>
              </View>
            ) : (
              <>
                <TextInput
                  accessibilityLabel="Lyrics"
                  autoFocus={adding}
                  multiline={adding}
                  placeholder="Write or paste lyrics…"
                  placeholderTextColor={c.muted}
                  style={[
                    s.input,
                    {
                      fontSize: 21,
                      minHeight: adding ? 150 : 56,
                      textAlignVertical: "top",
                    },
                  ]}
                  value={draft.text}
                  onChangeText={(text) => {
                    set(adding ? { ...draft, text } : rewrite(draft, text));
                    pick(0);
                    after(1);
                  }}
                />
                <TextInput
                  style={s.input}
                  accessibilityLabel="Singer"
                  returnKeyType="done"
                  placeholder="Singer"
                  placeholderTextColor={c.muted}
                  value={draft.singer ?? ""}
                  onChangeText={(singer) => set({ ...draft, singer })}
                />
                {adding && (
                  <>
                    <Text style={s.label}>
                      One line per cue. LRC timestamps override the start time.
                      Bracketed section headings are skipped.
                    </Text>
                    <Step
                      name="Bars per line"
                      value={bars}
                      min={1}
                      max={16}
                      step={1}
                      on={count}
                    />
                  </>
                )}
                <View style={s.card}>
                  <Step
                    name="Start"
                    unit="s"
                    value={draft.start}
                    min={0}
                    max={Math.max(song.duration, draft.start + 1)}
                    step={0.05}
                    on={(v) =>
                      set(retime(draft, v, v + draft.end - draft.start))
                    }
                  />
                  <View style={s.row}>
                    <Button
                      label="At playhead"
                      on={() =>
                        set(retime(draft, time, time + draft.end - draft.start))
                      }
                    />
                    <Button label="Go to" on={() => seek(draft.start)} />
                    <Button label={playing ? "Pause" : "Play"} on={toggle} />
                  </View>
                  {!adding && (
                    <>
                      <Step
                        name="Beats"
                        value={(draft.end - draft.start) / beat}
                        min={0.25}
                        max={128}
                        step={0.25}
                        on={(v) =>
                          set(
                            retime(draft, draft.start, draft.start + v * beat),
                          )
                        }
                      />
                      <View style={s.row}>
                        <Button
                          label="Time words"
                          disabled={!draft.text.trim()}
                          on={() => {
                            const next = lines.find(
                              (l) => l.start > draft.start,
                            );
                            set(
                              spread({
                                ...draft,
                                end: next?.start ?? draft.end,
                              }),
                            );
                          }}
                        />
                        <Button
                          label="Tap along"
                          disabled={!draft.text.trim()}
                          on={startTap}
                        />
                      </View>
                    </>
                  )}
                </View>
                {!adding && (
                  <>
                    <View style={s.row}>
                      {draft.words.map((w, i) => (
                        <Button
                          key={i}
                          active={wi === i}
                          label={(w.joined ? "·" : "") + w.text}
                          on={() => {
                            pick(i);
                            after(1);
                            seek(w.start);
                          }}
                        />
                      ))}
                    </View>
                    {word && (
                      <View style={s.card}>
                        <TextInput
                          style={s.input}
                          accessibilityLabel="Say it like"
                          returnKeyType="done"
                          placeholder="Say it like"
                          placeholderTextColor={c.muted}
                          value={word.say ?? ""}
                          onChangeText={(say) => change({ say })}
                        />
                        <View style={s.row}>
                          <Button
                            label={
                              word.pitch == null
                                ? "Set melody"
                                : "Clear " +
                                  pitchName(word.pitch, flatKey(song.key))
                            }
                            on={() =>
                              change({ pitch: word.pitch == null ? 60 : null })
                            }
                          />
                          {word.pitch != null && (
                            <>
                              <Button
                                label="−"
                                disabled={word.pitch <= 0}
                                on={() => change({ pitch: word.pitch! - 1 })}
                              />
                              <Button
                                label="+"
                                disabled={word.pitch >= 127}
                                on={() => change({ pitch: word.pitch! + 1 })}
                              />
                            </>
                          )}
                        </View>
                        <Step
                          name="Entrance"
                          value={word.start}
                          min={draft.words[wi - 1]?.end ?? draft.start}
                          max={word.end - 0.02}
                          step={0.02}
                          on={(start) => change({ start })}
                        />
                        <Step
                          name="Release"
                          value={word.end}
                          min={word.start + 0.02}
                          max={draft.words[wi + 1]?.start ?? draft.end}
                          step={0.02}
                          on={(end) => change({ end })}
                        />
                        {Array.from(word.text).length > 1 && (
                          <Step
                            name="After letter"
                            value={cut}
                            min={1}
                            max={Array.from(word.text).length - 1}
                            step={1}
                            on={after}
                          />
                        )}
                        <View style={s.row}>
                          <Button
                            label="Stress"
                            active={word.stress}
                            on={() => change({ stress: !word.stress })}
                          />
                          {Array.from(word.text).length > 1 && (
                            <Button
                              label="Split syllable"
                              on={() => replace(wi, 1, ...split(word, cut))}
                            />
                          )}
                          {word.joined && wi > 0 && (
                            <Button
                              label="Join"
                              on={() => {
                                const prev = draft.words[wi - 1];
                                replace(wi - 1, 2, {
                                  ...prev,
                                  end: word.end,
                                  text: prev.text + word.text,
                                });
                                pick(wi - 1);
                              }}
                            />
                          )}
                        </View>
                      </View>
                    )}
                    <Button
                      label="Remove lyric"
                      disabled={busy}
                      on={() => commit(true)}
                    />
                  </>
                )}
              </>
            )}
          </ScrollView>
        </View>
      </Modal>
    </View>
  );
}
