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
  boxed,
  drumName,
  duplicateNotes,
  loudness,
  moveNotes,
  removeNotes,
  stretchNotes,
  type Picks,
  type Tone,
} from "./midi/model";
import { usePreview } from "./midi/preview";
import { noteLabel } from "./spoken";

const accent = c.sky;
const sounds = {
  keys: "Keys",
  bass: "Bass",
  drums: "Drums",
  strings: "Strings",
};
const commands: Record<string, Icon> = {
  Undo: icons.Undo,
  Redo: icons.Redo,
  "‹": icons.ChevronLeft,
  "›": icons.ChevronRight,
  "↓": icons.ChevronDown,
  "↑": icons.ChevronUp,
  "+": icons.Plus,
  Copy: icons.Copy,
  Delete: icons.Trash,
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
  const ink = brand ? c.onPrimary : active === false ? c.muted : c.foreground;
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
  /** The note under the finger, or none while drawing a box. */
  i: number;
  resize: boolean;
  moved: boolean;
  wasSelected: boolean;
};
type Box = { from: number; to: number; low: number; high: number };
const widths = [8, 16, 32];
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
  const [picks, select] = useState<Picks>([]),
    [picking, setPicking] = useState(false),
    [box, draw] = useState<Box>(),
    [wide, widen] = useState(0),
    [velocity, setVelocity] = useState(0.8);
  const [size, measure] = useState({ width: 350, height: 350 });
  const [center, setCenter] = useState(
    notes[0]?.pitch ?? (sound === "drums" ? 40 : sound === "bass" ? 41 : 64),
  );
  const velocityWidth = useRef(1);
  const drag = useRef<Drag | null>(null),
    [ghost, setGhost] = useState<MidiEdit | null>(null);
  const flat = flatKey(song.key);
  const bar = (song.meter[0] * 4) / song.meter[1],
    cols = widths[wide],
    span = step * cols;
  const from = Math.min(
    page,
    Math.max(0, (Math.ceil(beats / span) - 1) * span),
  );
  const keyWidth = sound === "drums" ? 84 : 50;
  const rows = clamp(Math.floor(size.height / 29), 4, 24),
    top = clamp(center + Math.floor(rows / 2), rows - 1, 127);
  const row = size.height / rows,
    col = (size.width - keyWidth) / cols,
    unit = col / step;
  const chosen = picks.map((i) => notes[i]).filter(Boolean),
    current: Tone | undefined = chosen[0],
    many = chosen.length > 1;
  const nameOf = (pitch: number) =>
    (sound === "drums" && drumName(pitch)) || pitchName(pitch, flat);
  const blocked =
    clip !== null &&
    (original.current.truncated ||
      track === null ||
      !original.current.tracks[track]?.clips[clip]?.notes);
  function change(next: MidiEdit, then: Picks = []) {
    preview.stop();
    setError("");
    setPast([...past.slice(-49), edit]);
    setFuture([]);
    setEdit(next);
    select(then);
  }
  function history(undo: boolean) {
    const list = undo ? past : future,
      target = list[list.length - 1];
    if (!target) return;
    preview.stop();
    select([]);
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
    change({ ...edit, notes: notes.map((old, k) => (i === k ? n : old)) }, [i]);
    feel("pick");
    audition(n.pitch, n.velocity);
  }
  const erase = (gone: Picks) => change(removeNotes(edit, gone));
  function setLoudness(v: number) {
    setVelocity(v);
    if (!chosen.length) return;
    change(loudness(edit, picks, v), picks);
    feel("pick");
    audition(chosen[0].pitch, v);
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
    if (i < 0 && picking) {
      drag.current = {
        x,
        y,
        i,
        resize: false,
        moved: false,
        wasSelected: false,
      };
      return;
    }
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
        [notes.length],
      );
      audition(pitch);
      return;
    }
    const n = notes[i];
    const wasSelected = picks.includes(i);
    drag.current = {
      x,
      y,
      i,
      wasSelected,
      moved: false,
      resize:
        (n.start + n.duration - at) * unit <
        Math.min(14, n.duration * unit * 0.38),
    };
    if (!wasSelected) select(picking ? [...picks, i] : [i]);
  }
  function move(e: GestureResponderEvent) {
    const d = drag.current;
    if (!d) return;
    const { locationX: x, locationY: y } = e.nativeEvent,
      dx = x - d.x,
      dy = y - d.y;
    if (Math.abs(dx) + Math.abs(dy) < 6 && !d.moved) return;
    d.moved = true;
    if (d.i < 0) {
      const pitch = (y: number) => top - Math.floor(y / row);
      draw({
        from: from + Math.min(x, d.x) / unit,
        to: from + Math.max(x, d.x) / unit,
        low: Math.min(pitch(y), pitch(d.y)),
        high: Math.max(pitch(y), pitch(d.y)),
      });
      return;
    }
    const delta = Math.round(dx / col) * step;
    setGhost(
      d.resize
        ? stretchNotes(edit, picks, delta, step)
        : moveNotes(edit, picks, delta, -Math.round(dy / row)),
    );
  }
  function finish() {
    const d = drag.current;
    drag.current = null;
    setGhost(null);
    draw(undefined);
    if (!d) return;
    if (d.i < 0) return select(box ? boxed(notes, box) : []);
    if (d.moved) {
      if (!ghost) return;
      change(ghost, picks);
      feel("pick");
      const n = ghost.notes[d.i];
      if (n) audition(n.pitch, n.velocity);
    } else if (picking) {
      if (d.wasSelected) select(picks.filter((i) => i !== d.i));
    } else if (d.wasSelected && !many) erase([d.i]);
    else {
      // One tap on a note inside a group picks just that note.
      select([d.i]);
      audition(notes[d.i].pitch, notes[d.i].velocity);
    }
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
  const visible = (ghost ?? edit).notes
    .map((n, i) => ({ n, i, on: picks.includes(i) }))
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
              {
                flex: 1,
                minWidth: 0,
                textAlign: "center",
                fontSize: 17,
                height: 40,
              },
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
            <ScrollView
              horizontal
              showsHorizontalScrollIndicator={false}
              style={{ flexGrow: 0, flexShrink: 0 }}
              contentContainerStyle={s.row}
            >
              <Btn
                label="Select"
                active={picking}
                hint="Select several notes"
                action={() => {
                  setPicking(!picking);
                  if (picking) select([]);
                }}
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
              <Btn
                label={"1/" + 4 / step}
                hint={"Grid 1/" + 4 / step + ". Change"}
                action={() => {
                  const next = step === 0.125 ? 1 : step / 2;
                  setStep(next);
                  setPage(Math.floor(from / (next * cols)) * next * cols);
                }}
              />
              <Btn
                label={cols + " steps"}
                hint={"Showing " + cols + " steps. Change"}
                action={() => {
                  const next = (wide + 1) % widths.length,
                    span = step * widths[next];
                  widen(next);
                  setPage(Math.floor(from / span) * span);
                }}
              />
              <Btn
                label="Quantize"
                disabled={!notes.length}
                action={() => change(quantize(edit, step), picks)}
              />
              {picking && (
                <Btn
                  label="All"
                  hint="Select all notes"
                  disabled={!notes.length}
                  action={() => select(notes.map((_, i) => i))}
                />
              )}
            </ScrollView>
            <View
              style={{
                flexDirection: "row",
                height: 18,
                paddingLeft: keyWidth,
              }}
            >
              {Array.from({ length: cols }, (_, i) => (
                <Text
                  key={i}
                  numberOfLines={1}
                  style={[s.small, { width: col, overflow: "visible" }]}
                >
                  {i * step + from < beats && i % (cols / 4) === 0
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
                  label = nameOf(pitch),
                  black = isBlack(pitch);
                return (
                  <View
                    key={i}
                    style={{
                      height: row,
                      backgroundColor: black ? "#232323" : "#343434",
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
                        backgroundColor: black ? "#0d0d0d" : "#c9c9c9",
                      }}
                    >
                      <Text
                        numberOfLines={1}
                        style={[
                          s.small,
                          {
                            paddingLeft: 5,
                            color: black ? c.foreground : "#1b1b1b",
                          },
                        ]}
                      >
                        {label}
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
                  ...{ touchAction: "none", userSelect: "none" },
                }}
                onStartShouldSetResponder={() => true}
                onResponderGrant={begin}
                onResponderMove={move}
                onResponderRelease={finish}
                onResponderTerminate={() => {
                  drag.current = null;
                  setGhost(null);
                  draw(undefined);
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
                          (startBeat + from + i * step) % bar === 0
                            ? "#8a8a8a"
                            : (from + i * step) % 1 === 0
                              ? "#5a5a5a"
                              : "#1c1c1c",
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
                      backgroundColor: "#0b0b0bcc",
                    }}
                  />
                  {visible.map(({ n, i, on }) => (
                    <View
                      key={i}
                      accessible
                      accessibilityRole="adjustable"
                      accessibilityLabel={noteLabel(
                        nameOf(n.pitch),
                        location(startBeat + n.start),
                        n.duration,
                      )}
                      accessibilityState={{ selected: on }}
                      accessibilityActions={[
                        { name: "activate", label: "Select" },
                        { name: "increment", label: "Up a semitone" },
                        { name: "decrement", label: "Down a semitone" },
                        { name: "delete", label: "Delete" },
                      ]}
                      onAccessibilityAction={(e) => {
                        const action = e.nativeEvent.actionName;
                        if (action === "delete") return erase([i]);
                        if (action === "activate") {
                          select(
                            picking && !on
                              ? [...picks, i]
                              : picking
                                ? picks.filter((k) => k !== i)
                                : [i],
                          );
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
                        backgroundColor: on ? c.emerald : accent,
                        opacity: on ? 1 : 0.45 + 0.55 * n.velocity,
                        borderRadius: 4,
                        overflow: "hidden",
                        justifyContent: "center",
                      }}
                    >
                      <Text
                        numberOfLines={1}
                        style={[s.small, { color: "#141414", paddingLeft: 3 }]}
                      >
                        {nameOf(n.pitch)}
                      </Text>
                      {on && (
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
                  {box && (
                    <View
                      style={{
                        position: "absolute",
                        left: (box.from - from) * unit,
                        width: (box.to - box.from) * unit,
                        top: (top - box.high) * row,
                        height: (box.high - box.low + 1) * row,
                        borderWidth: 1,
                        borderColor: c.foreground,
                        backgroundColor: "#ffffff1a",
                      }}
                    />
                  )}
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
                  setLoudness(v);
                }}
                style={{ flex: 1, height: 44, justifyContent: "center" }}
                onPress={(e) => {
                  const v = clamp(
                    e.nativeEvent.locationX / velocityWidth.current,
                    1 / 127,
                    1,
                  );
                  setLoudness(v);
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
                  <Text
                    numberOfLines={1}
                    style={[s.small, { flex: 1, textAlign: "center" }]}
                  >
                    {many
                      ? chosen.length + " notes"
                      : nameOf(current.pitch) +
                        " · " +
                        Number(current.duration.toFixed(2)) +
                        " bt"}
                  </Text>
                  <Btn
                    label="−"
                    hint={many ? "Shorten notes" : "Shorten note"}
                    disabled={chosen.every((n) => n.duration <= step)}
                    action={() =>
                      change(stretchNotes(edit, picks, -step, step), picks)
                    }
                  />
                  <Btn
                    label="+"
                    hint={many ? "Lengthen notes" : "Lengthen note"}
                    disabled={chosen.every(
                      (n) => n.start + n.duration >= beats,
                    )}
                    action={() =>
                      change(stretchNotes(edit, picks, step, step), picks)
                    }
                  />
                  <Btn
                    label="Copy"
                    hint="Repeat after"
                    action={() => {
                      const next = duplicateNotes(edit, picks, step);
                      if (next.picks === picks)
                        return setError("No room left. Extend the clip first.");
                      change(next.edit, next.picks);
                    }}
                  />
                  <Btn
                    label="Delete"
                    hint={many ? "Delete notes" : "Delete note"}
                    action={() => erase(picks)}
                  />
                </>
              ) : (
                <Text style={[s.small, { flex: 1 }]}>
                  {notes.length} notes · {song.bpm} BPM · {song.meter.join("/")}
                </Text>
              )}
            </View>
            <Text style={error ? s.error : s.small}>
              {error ||
                (picking
                  ? chosen.length
                    ? "Drag a selected note to move them all."
                    : "Draw a box around notes, or tap them."
                  : current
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
    minWidth: 40,
    minHeight: 40,
    borderRadius: 10,
    paddingHorizontal: 8,
    alignItems: "center",
    justifyContent: "center",
  },
  text: { fontFamily: font.bold, fontSize: 13, color: c.foreground },
  small: { fontFamily: font.medium, fontSize: 12, color: c.muted },
  error: { fontFamily: font.medium, fontSize: 13, color: c.onDanger },
});
