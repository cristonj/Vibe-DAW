import { icons, type Icon } from "./icons";
import { Key, feel } from "./Hardware";
import { clipChanged } from "./state";
import React, { useRef, useState } from "react";
import {
  View,
  Text,
  Pressable,
  TextInput,
  ScrollView,
  StyleSheet,
  type GestureResponderEvent,
} from "react-native";
import { SafeAreaView } from "react-native-safe-area-context";

import { c, font } from "./theme";
import type { Song, SongEdit, MidiEdit } from "./state";
import {
  initial,
  clamp,
  flatKey,
  isBlack,
  pitchName,
  quantize,
  repeat,
  type Tone,
} from "./midi/model";
import { usePreview } from "./midi/preview";
import { noteLabel } from "./spoken";

const accent = c.sky,
  keyWidth = 50;
const sounds = {
  keys: "Keys",
  bass: "Bass",
  drums: "Drums",
  strings: "Strings",
};
const drums: Record<number, string> = {
  36: "Kick",
  38: "Snare",
  39: "Clap",
  42: "Hat",
  46: "Open",
  49: "Crash",
};
const commands: Record<string, Icon> = {
  Undo: icons.Undo,
  Redo: icons.Redo,
  "‹": icons.ChevronLeft,
  "›": icons.ChevronRight,
  "↓": icons.ChevronDown,
  "↑": icons.ChevronUp,
  "+": icons.Plus,
};
function Btn({
  label,
  action,
  active,
  emphasis,
  disabled,
  hint,
}: {
  label: string;
  action: () => void;
  active?: boolean;
  emphasis?: boolean;
  disabled?: boolean;
  hint?: string;
}) {
  const Glyph = commands[label];
  const brand = label === "Play" || label === "Play here";
  const ink = brand
    ? c.onPrimary
    : active === false
      ? c.muted
      : c.foreground;
  return (
    <Key
      label={hint ?? label}
      on={action}
      style={s.btn}
      active={active}
      emphasis={emphasis}
      disabled={disabled}
      brand={brand}
    >
      {Glyph ? (
        <Glyph size={21} color={ink} />
      ) : (
        <Text style={[s.text, { color: ink }]}>{label}</Text>
      )}
    </Key>
  );
}
type Props = {
  song: Song;
  track: number | null;
  clip: number | null;
  save: (edit: SongEdit) => Promise<void>;
  close: () => void;
};
type Drag = {
  x: number;
  y: number;
  i: number;
  resize: boolean;
  original: Tone;
  moved: boolean;
  wasSelected: boolean;
};
export default function Midi({ song, track, clip, save, close }: Props) {
  const original = useRef(song);
  const conflict = React.useMemo(
    () => clipChanged(original.current, song, track, clip),
    [song, track, clip],
  );
  const [edit, setEdit] = useState(() => initial(song, track, clip));
  const { notes, beats, sound, startBeat } = edit;
  const [name, setName] = useState(edit.name);
  const [past, setPast] = useState<MidiEdit[]>([]),
    [future, setFuture] = useState<MidiEdit[]>([]);
  const [error, setError] = useState(""),
    [busy, setBusy] = useState(false);
  const preview = usePreview(setError);
  const [step, setStep] = useState(0.5),
    [page, setPage] = useState(0);
  const [selected, select] = useState(-1),
    [velocity, setVelocity] = useState(0.8);
  const [size, measure] = useState({ width: 350, height: 350 });
  const [center, setCenter] = useState(
    notes[0]?.pitch ?? (sound === "drums" ? 40 : sound === "bass" ? 41 : 64),
  );
  const velocityWidth = useRef(1);
  const drag = useRef<Drag | null>(null),
    [ghost, setGhost] = useState<Tone | null>(null);
  const flat = flatKey(song.key);
  const bar = (song.meter[0] * 4) / song.meter[1],
    cols = 8,
    span = step * cols;
  const from = Math.min(
    page,
    Math.max(0, (Math.ceil(beats / span) - 1) * span),
  );
  const rows = clamp(Math.floor(size.height / 29), 4, 24),
    top = clamp(center + Math.floor(rows / 2), rows - 1, 127);
  const row = size.height / rows,
    col = (size.width - keyWidth) / cols,
    unit = col / step;
  const current = notes[selected];
  const blocked =
    clip !== null &&
    (original.current.truncated ||
      track === null ||
      !original.current.tracks[track]?.clips[clip]?.notes);
  function change(next: MidiEdit, i = -1) {
    preview.stop();
    setError("");
    setPast([...past.slice(-49), edit]);
    setFuture([]);
    setEdit(next);
    select(i);
  }
  function history(undo: boolean) {
    const list = undo ? past : future,
      target = list[list.length - 1];
    if (!target) return;
    preview.stop();
    select(-1);
    setError("");
    setPast(undo ? past.slice(0, -1) : [...past, edit]);
    setFuture(undo ? [...future, edit] : future.slice(0, -1));
    setEdit(target);
  }
  function audition(pitch: number, v = velocity, instrument = sound) {
    void preview.play(
      [{ pitch, velocity: v, start: 0, duration: 0.5 }],
      instrument,
      60,
      0.5,
    );
  }
  function replace(i: number, n: Tone) {
    change({ ...edit, notes: notes.map((old, k) => (i === k ? n : old)) }, i);
    feel("pick");
    audition(n.pitch, n.velocity);
  }
  function erase(i: number) {
    change({ ...edit, notes: notes.filter((_, k) => i !== k) });
  }
  function begin(e: GestureResponderEvent) {
    feel("pick");
    const { locationX: x, locationY: y } = e.nativeEvent,
      pitch = top - Math.floor(y / row);
    const at = from + x / unit;
    const i = notes.findLastIndex(
      (n) =>
        n.pitch === pitch &&
        n.start <= at &&
        at < n.start + Math.max(n.duration, 6 / unit),
    );
    if (i < 0) {
      const start = from + Math.floor(x / col) * step;
      if (start >= beats || pitch < 0 || start < 0) return;
      change(
        {
          ...edit,
          notes: [
            ...notes,
            { start, pitch, duration: Math.min(step, beats - start), velocity },
          ],
        },
        notes.length,
      );
      audition(pitch);
      return;
    }
    const n = notes[i];
    drag.current = {
      x,
      y,
      i,
      original: n,
      wasSelected: i === selected,
      moved: false,
      resize:
        (n.start + n.duration - at) * unit <
        Math.min(14, n.duration * unit * 0.38),
    };
    select(i);
  }
  function move(e: GestureResponderEvent) {
    const d = drag.current;
    if (!d) return;
    const dx = e.nativeEvent.locationX - d.x,
      dy = e.nativeEvent.locationY - d.y;
    if (Math.abs(dx) + Math.abs(dy) < 6 && !d.moved) return;
    d.moved = true;
    const delta = Math.round(dx / col) * step,
      n = d.original;
    setGhost(
      d.resize
        ? {
            ...n,
            duration: clamp(
              n.duration + delta,
              Math.min(step, n.duration),
              beats - n.start,
            ),
          }
        : {
            ...n,
            pitch: clamp(n.pitch - Math.round(dy / row), 0, 127),
            start: clamp(n.start + delta, 0, beats - n.duration),
          },
    );
  }
  function finish() {
    const d = drag.current;
    drag.current = null;
    setGhost(null);
    if (!d) return;
    if (d.moved) {
      if (ghost) replace(d.i, ghost);
    } else if (d.wasSelected) erase(d.i);
    else audition(d.original.pitch, d.original.velocity);
  }
  async function submit() {
    if (busy || blocked) return;
    setBusy(true);
    preview.stop();
    setError("");
    try {
      const next = { ...edit, name: name.trim() || sounds[sound] };
      await save(
        conflict
          ? {
              ...next,
              track: null,
              clip: null,
              notes: next.notes.map(({ index, ...n }) => n),
            }
          : next,
      );
      close();
    } catch (e) {
      setError(e instanceof Error ? e.message : "Couldn’t save this clip.");
      setBusy(false);
    }
  }
  const visible = notes
    .map((n, i) => ({ n: i === selected && ghost ? ghost : n, i }))
    .filter(({ n }) => n.start < from + span && n.start + n.duration > from);
  const location = (beat: number) =>
    1 +
    Math.floor(beat / bar) +
    "." +
    Number((1 + ((beat % bar) * song.meter[1]) / 4).toFixed(2));
  const previewStart = (beats * 60) / song.bpm > 30 ? from : 0;
  const canShrink =
    beats > bar &&
    notes.every((n) => n.start + n.duration <= beats - bar + 1e-7);
  return (
    <SafeAreaView style={{ flex: 1, backgroundColor: c.screen }}>
      <View
        pointerEvents={busy ? "none" : "auto"}
        style={{ flex: 1, gap: 6, paddingHorizontal: 8, paddingVertical: 6 }}
      >
        <View style={s.row}>
          <Btn label="Cancel" action={close} />
          <TextInput
            accessibilityLabel="Clip name"
            style={[
              s.text,
              { flex: 1, textAlign: "center", fontSize: 17, height: 40 },
            ]}
            value={name}
            onChangeText={setName}
            placeholder={sounds[sound]}
            placeholderTextColor={c.muted}
            returnKeyType="done"
          />
          <Btn
            emphasis
            label={busy ? "Saving…" : conflict ? "Save copy" : "Save"}
            disabled={
              busy ||
              !!blocked ||
              (!notes.length && (clip === null || conflict))
            }
            action={submit}
          />
        </View>
        {conflict && (
          <Text style={s.small}>
            The original clip changed. Save a copy on a new track to keep both
            versions.
          </Text>
        )}
        {blocked ? (
          <Text style={s.error}>
            This clip may be incomplete. Open the full song on desktop to edit
            it safely.
          </Text>
        ) : (
          <>
            <View
              style={[
                s.row,
                {
                  borderRadius: 15,
                  padding: 4,
                  justifyContent: "space-around",
                },
              ]}
            >
              {(Object.keys(sounds) as MidiEdit["sound"][]).map((k) => (
                <Btn
                  key={k}
                  label={sounds[k]}
                  disabled={track !== null && k !== sound}
                  active={sound === k}
                  action={() => {
                    if (k !== sound) change({ ...edit, sound: k });
                    if (!notes.length) {
                      setCenter(k === "drums" ? 40 : k === "bass" ? 41 : 64);
                      if (name === sounds[sound]) setName(sounds[k]);
                    }
                    audition(
                      k === "drums" ? 36 : k === "bass" ? 40 : 60,
                      0.8,
                      k,
                    );
                  }}
                />
              ))}
            </View>
            <ScrollView
              horizontal
              showsHorizontalScrollIndicator={false}
              style={{ flexGrow: 0, flexShrink: 0 }}
              contentContainerStyle={s.row}
            >
              <Btn
                label="−"
                hint="Move clip one bar earlier"
                disabled={!startBeat}
                action={() =>
                  change({ ...edit, startBeat: Math.max(0, startBeat - bar) })
                }
              />
              <Text style={s.text}>Start {location(startBeat)}</Text>
              <Btn
                label="+"
                hint="Move clip one bar later"
                action={() => change({ ...edit, startBeat: startBeat + bar })}
              />
              <Btn
                label="−"
                hint="Shorten clip by one bar"
                disabled={!canShrink}
                action={() => change({ ...edit, beats: beats - bar })}
              />
              <Text style={s.text}>
                {Number((beats / bar).toFixed(2))}{" "}
                {beats === bar ? "bar" : "bars"}
              </Text>
              <Btn
                label="+"
                hint="Extend clip by one bar"
                action={() => {
                  change({ ...edit, beats: beats + bar });
                  setPage(Math.floor(beats / span) * span);
                }}
              />
              <Btn
                label="Duplicate"
                disabled={!notes.length || notes.length > 4096}
                action={() => {
                  change(repeat(edit));
                  setPage(Math.floor(beats / span) * span);
                }}
              />
            </ScrollView>
            <View style={[s.row, { justifyContent: "space-between" }]}>
              <Btn
                label={"1/" + 4 / step}
                hint="Cycle grid resolution"
                action={() => {
                  const next = step === 0.25 ? 1 : step / 2;
                  setStep(next);
                  setPage(Math.floor(from / (next * cols)) * next * cols);
                }}
              />
              <Btn
                label="Quantize"
                disabled={!notes.length}
                action={() => change(quantize(edit, step))}
              />
              <Btn
                label="Undo"
                disabled={!past.length}
                action={() => history(true)}
              />
              <Btn
                label="Redo"
                disabled={!future.length}
                action={() => history(false)}
              />
            </View>
            <View
              style={{
                flexDirection: "row",
                height: 18,
                paddingLeft: keyWidth,
              }}
            >
              {Array.from({ length: cols }, (_, i) => (
                <Text key={i} style={[s.small, { width: col }]}>
                  {i * step + from < beats && (i % 2 === 0 || step >= 1)
                    ? location(startBeat + from + i * step)
                    : ""}
                </Text>
              ))}
            </View>
            <View
              style={{ flex: 1, minHeight: 90, overflow: "hidden" }}
              onLayout={(e) => measure(e.nativeEvent.layout)}
            >
              {Array.from({ length: rows }, (_, i) => {
                const pitch = top - i,
                  label = pitchName(pitch, flat),
                  black = isBlack(pitch);
                return (
                  <View
                    key={i}
                    style={{
                      height: row,
                      backgroundColor: black ? "#20232e" : "#303441",
                      borderBottomColor: c.screen,
                      borderBottomWidth: 1,
                    }}
                  >
                    <Pressable
                      accessibilityLabel={"Play " + label}
                      onPress={() => {
                        feel("pick");
                        audition(pitch);
                      }}
                      style={{
                        width: keyWidth - 3,
                        flex: 1,
                        borderRadius: 3,
                        justifyContent: "center",
                        backgroundColor: black ? "#0b0c14" : "#c4c8d8",
                      }}
                    >
                      <Text
                        style={[
                          s.small,
                          {
                            paddingLeft: 5,
                            color: black ? c.foreground : "#171a27",
                          },
                        ]}
                      >
                        {sound === "drums" ? (drums[pitch] ?? label) : label}
                      </Text>
                    </Pressable>
                  </View>
                );
              })}
              <View
                style={{
                  position: "absolute",
                  left: keyWidth,
                  right: 0,
                  top: 0,
                  bottom: 0,
                  overflow: "hidden",
                  ...{ touchAction: "none" },
                }}
                onStartShouldSetResponder={() => true}
                onResponderGrant={begin}
                onResponderMove={move}
                onResponderRelease={finish}
                onResponderTerminate={() => {
                  drag.current = null;
                  setGhost(null);
                }}
              >
                <View pointerEvents="none" style={StyleSheet.absoluteFill}>
                  {Array.from({ length: cols }, (_, i) => (
                    <View
                      key={i}
                      style={{
                        position: "absolute",
                        top: 0,
                        bottom: 0,
                        left: i * col,
                        width: col,
                        borderLeftWidth: 1,
                        borderLeftColor:
                          (from + i * step) % 1 === 0 ? "#535970" : "#191b28",
                      }}
                    />
                  ))}
                  <View
                    style={{
                      position: "absolute",
                      left: (beats - from) * unit,
                      right: 0,
                      top: 0,
                      bottom: 0,
                      backgroundColor: "#090b14cc",
                    }}
                  />
                  {visible.map(({ n, i }) => (
                    <View
                      key={i}
                      accessible
                      accessibilityRole="adjustable"
                      accessibilityLabel={noteLabel(
                        (sound === "drums" && drums[n.pitch]) ||
                          pitchName(n.pitch, flat),
                        location(startBeat + n.start),
                        n.duration,
                      )}
                      accessibilityState={{ selected: i === selected }}
                      accessibilityActions={[
                        { name: "activate", label: "Select" },
                        { name: "increment", label: "Up a semitone" },
                        { name: "decrement", label: "Down a semitone" },
                        { name: "delete", label: "Delete" },
                      ]}
                      onAccessibilityAction={(e) => {
                        const action = e.nativeEvent.actionName;
                        if (action === "delete") return erase(i);
                        if (action === "activate") {
                          select(i);
                          return audition(n.pitch, n.velocity);
                        }
                        replace(i, {
                          ...n,
                          pitch: clamp(
                            n.pitch + (action === "increment" ? 1 : -1),
                            0,
                            127,
                          ),
                        });
                      }}
                      style={{
                        position: "absolute",
                        left: (n.start - from) * unit,
                        top: (top - n.pitch) * row + 1,
                        height: row - 3,
                        width: Math.max(6, n.duration * unit - 1),
                        backgroundColor: i === selected ? c.emerald : accent,
                        opacity: i === selected ? 1 : 0.45 + 0.55 * n.velocity,
                        borderRadius: 4,
                        overflow: "hidden",
                        justifyContent: "center",
                      }}
                    >
                      <Text
                        numberOfLines={1}
                        style={[s.small, { color: "#151123", paddingLeft: 3 }]}
                      >
                        {pitchName(n.pitch, flat)}
                      </Text>
                      {i === selected && (
                        <View
                          style={{
                            position: "absolute",
                            right: 3,
                            width: 3,
                            height: "60%",
                            backgroundColor: "#67429a",
                          }}
                        />
                      )}
                    </View>
                  ))}
                </View>
              </View>
            </View>
            <View style={[s.row, { justifyContent: "space-between" }]}>
              <Btn
                label="↓"
                hint="Lower pitches"
                disabled={top === rows - 1}
                action={() =>
                  setCenter(top - Math.floor(rows / 2) - Math.min(12, rows - 1))
                }
              />
              <Btn
                label="↑"
                hint="Higher pitches"
                disabled={top === 127}
                action={() =>
                  setCenter(top - Math.floor(rows / 2) + Math.min(12, rows - 1))
                }
              />
              <Btn
                label="‹"
                hint="Previous beats"
                disabled={!from}
                action={() => setPage(from - span)}
              />
              <Text style={s.small}>
                {location(from + startBeat)} / {location(startBeat + beats)}
              </Text>
              <Btn
                label="›"
                hint="Next beats"
                disabled={from + span >= beats}
                action={() => setPage(from + span)}
              />
            </View>
            <View style={s.row}>
              <Text style={s.text}>
                Velocity {Math.round(127 * (current?.velocity ?? velocity))}
              </Text>
              <Pressable
                accessibilityRole="adjustable"
                accessibilityLabel="Velocity"
                accessibilityValue={{
                  min: 1,
                  max: 127,
                  now: Math.round(127 * (current?.velocity ?? velocity)),
                }}
                accessibilityActions={[
                  { name: "increment" },
                  { name: "decrement" },
                ]}
                onAccessibilityAction={(e) => {
                  const v = clamp(
                    (current?.velocity ?? velocity) +
                      (e.nativeEvent.actionName === "increment" ? 8 : -8) / 127,
                    1 / 127,
                    1,
                  );
                  setVelocity(v);
                  if (current) replace(selected, { ...current, velocity: v });
                }}
                style={{ flex: 1, height: 36, justifyContent: "center" }}
                onPress={(e) => {
                  const v = clamp(
                    e.nativeEvent.locationX / velocityWidth.current,
                    1 / 127,
                    1,
                  );
                  setVelocity(v);
                  if (current) replace(selected, { ...current, velocity: v });
                }}
                onLayout={(e) =>
                  (velocityWidth.current = e.nativeEvent.layout.width)
                }
              >
                <View
                  pointerEvents="none"
                  style={{
                    height: 7,
                    borderRadius: 6,
                    backgroundColor: c.subtle,
                  }}
                >
                  <View
                    style={{
                      height: 7,
                      borderRadius: 6,
                      width: ((current?.velocity ?? velocity) * 100 +
                        "%") as `${number}%`,
                      backgroundColor: accent,
                    }}
                  />
                </View>
              </Pressable>
            </View>
            <View style={s.row}>
              <Btn
                active={preview.playing || undefined}
                label={
                  preview.playing
                    ? "Stop"
                    : (beats * 60) / song.bpm > 30
                      ? "Play here"
                      : "Play"
                }
                disabled={!notes.length}
                action={() =>
                  preview.playing
                    ? preview.stop()
                    : preview.play(
                        notes.map((n) => ({
                          ...n,
                          start: n.start - previewStart,
                        })),
                        sound,
                        song.bpm,
                        beats - previewStart,
                        true,
                      )
                }
              />
              {current ? (
                <>
                  <Text style={[s.small, { flex: 1, textAlign: "center" }]}>
                    {pitchName(current.pitch, flat)} ·{" "}
                    {Number(current.duration.toFixed(2))} bt
                  </Text>
                  <Btn
                    label="−"
                    hint="Shorten note"
                    disabled={current.duration <= step}
                    action={() =>
                      replace(selected, {
                        ...current,
                        duration: current.duration - step,
                      })
                    }
                  />
                  <Btn
                    label="+"
                    hint="Lengthen note"
                    disabled={current.start + current.duration >= beats}
                    action={() =>
                      replace(selected, {
                        ...current,
                        duration: Math.min(
                          beats - current.start,
                          current.duration + step,
                        ),
                      })
                    }
                  />
                  <Btn label="Delete" action={() => erase(selected)} />
                </>
              ) : (
                <Text style={[s.small, { flex: 1 }]}>
                  {notes.length} notes · {song.bpm} BPM · {song.meter.join("/")}
                </Text>
              )}
            </View>
            <Text style={error ? s.error : s.small}>
              {error ||
                (current
                  ? "Drag to move or pull the right edge. Tap again to delete."
                  : "Tap to add or select notes. Tap a piano key to listen.")}
            </Text>
          </>
        )}
      </View>
    </SafeAreaView>
  );
}
const s = StyleSheet.create({
  row: { flexDirection: "row", alignItems: "center", gap: 5 },
  btn: {
    backgroundColor: c.groupedCard,
    minWidth: 35,
    minHeight: 37,
    borderRadius: 10,
    paddingHorizontal: 8,
    alignItems: "center",
    justifyContent: "center",
  },
  text: { fontFamily: font.bold, fontSize: 13, color: c.foreground },
  small: { fontFamily: font.medium, fontSize: 12, color: c.muted },
  error: { fontFamily: font.medium, fontSize: 13, color: c.onDanger },
});
