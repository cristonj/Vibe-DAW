import {
  icons,
  IconPause,
  IconPlay,
  IconPencil,
  IconExternalLink,
} from "./icons";
import { supports } from "./connect";
import { NameSheet } from "./NameSheet";
import React, { useEffect, useRef, useState } from "react";
import {
  Alert,
  AppState,
  ScrollView,
  Settings,
  Share,
  Switch,
  View,
} from "react-native";
import {
  createAudioPlayer,
  useAudioPlayer,
  useAudioPlayerStatus,
  useAudioRecorder,
  RecordingPresets,
  requestRecordingPermissionsAsync,
  setAudioModeAsync,
} from "expo-audio";
import { File, Paths } from "expo-file-system";
import { Key, feel } from "./Hardware";
import { usePlayback } from "./Playback";
import { wav } from "./midi/model";
import {
  beatAt,
  countIn,
  openTracks,
  place as placeName,
  placeFinder,
  readTake,
  songName,
  takeBeat,
  takeName,
  takePlace,
  writeTake,
  type Take,
} from "./takeNotes";
import type { Song, SongEdit } from "./state";
import { Button, IconButton, Menu, Notice, Txt, Sheet, s, explain } from "./ui";
import { c, tabular } from "./theme";

type Props = {
  song: Song;
  time: number;
  busy: (value: boolean) => void;
  playing: boolean;
  toggle: () => void;
  save: (edit: SongEdit) => Promise<void>;
};
const playback = () =>
  setAudioModeAsync({ allowsRecording: false, playsInSilentMode: true });
const sleep = (ms: number) => new Promise((done) => setTimeout(done, ms));

function click(song: Song, time: number) {
  const count = countIn(song, time);
  const file = new File(Paths.cache, "count-" + Date.now() + ".wav");
  file.writeSync(wav(count.notes, "keys", count.bpm, count.beats));
  const player = createAudioPlayer(file.uri);
  return {
    ...count,
    play: () => player.play(),
    remove() {
      player.remove();
      if (file.exists) file.delete();
    },
  };
}
/** Puts one take in the song: which track, and how much earlier. */
function Send({
  take,
  song,
  time,
  audio,
  save,
  sent,
  back,
}: {
  take: Take;
  song: Song;
  time: number;
  audio: () => Promise<string>;
  save: Props["save"];
  sent: (track: string) => void;
  back: () => void;
}) {
  const [early, delay] = useState(() => Number(Settings.get("vibeEarly")) || 0),
    [track, pick] = useState<number | null>(null),
    [busy, wait] = useState(false),
    [error, fail] = useState("");
  const [here] = useState(() => beatAt(song, time));
  const known = takeBeat(take, song, early),
    beat = known ?? here;
  const free = openTracks(song, beat, take.seconds ?? 1);
  const target = track !== null && free.includes(track) ? track : null;
  const name = songName(take, song.tracks);
  async function send() {
    wait(true);
    fail("");
    try {
      await save({
        kind: "take",
        name,
        audio: await audio(),
        startBeat: beat,
        track: target,
      });
      sent(target === null ? name : song.tracks[target].name);
    } catch (e) {
      fail(explain(e));
      wait(false);
    }
  }
  const nudge = (by: number) => {
    const next = Math.max(-500, Math.min(500, early + by));
    delay(next);
    Settings.set({ vibeEarly: next });
  };
  return (
    <ScrollView contentContainerStyle={{ gap: 14 }}>
      <View style={s.row}>
        <Txt role="headline" weight="bold" style={s.fill} numberOfLines={1}>
          Send {take.name || "take"} to the song
        </Txt>
        <Key label="Back to takes" disabled={busy} on={back}>
          <Txt>Back</Txt>
        </Key>
      </View>
      {!!error && <Notice message={error} />}
      <Txt color={c.muted}>
        {known === undefined
          ? "This take has no saved position, so it goes to the playhead, bar " +
            placeName(song, here) +
            "."
          : "It goes where you recorded it, at bar " +
            placeName(song, beat) +
            "."}
      </Txt>
      <Txt role="label" weight="medium" color={c.muted}>
        Track
      </Txt>
      <View style={[s.row, { flexWrap: "wrap", gap: 8 }]}>
        <Button
          label="New track"
          selected={target === null}
          disabled={busy}
          on={() => pick(null)}
        />
        {free.map((i) => (
          <Button
            key={i}
            label={song.tracks[i].name}
            selected={target === i}
            disabled={busy}
            on={() => pick(i)}
          />
        ))}
      </View>
      <View style={[s.row, { gap: 8 }]}>
        <View style={s.fill}>
          <Txt>Move earlier</Txt>
          <Txt role="caption" color={c.muted}>
            Raise this if your takes come in late. Bluetooth headphones add the
            most delay. Vibe remembers it.
          </Txt>
        </View>
        <Key
          label="10 milliseconds less"
          disabled={busy || early <= -500}
          on={() => nudge(-10)}
          style={{ width: 44, minHeight: 42 }}
        >
          <Txt role="headline">−</Txt>
        </Key>
        <Txt
          accessibilityLabel={early + " milliseconds earlier"}
          style={[tabular, { minWidth: 58, textAlign: "center" }]}
        >
          {early} ms
        </Txt>
        <Key
          label="10 milliseconds more"
          disabled={busy || early >= 500}
          on={() => nudge(10)}
          style={{ width: 44, minHeight: 42 }}
        >
          <Txt role="headline">+</Txt>
        </Key>
      </View>
      <Button
        light
        full
        label={busy ? "Sending…" : "Send to song"}
        loading={busy}
        disabled={busy}
        on={() => void send()}
      />
    </ScrollView>
  );
}
export default function Takes({
  song,
  time,
  busy,
  playing,
  toggle,
  save,
}: Props) {
  const id = song.id;
  const recorder = useAudioRecorder(RecordingPresets.HIGH_QUALITY);
  const player = useAudioPlayer(null);
  const status = useAudioPlayerStatus(player);
  const backing = usePlayback();
  const [recording, mark] = useState(false),
    [pending, wait] = useState(false),
    [open, show] = useState(false),
    [takes, list] = useState<Take[]>([]),
    [loaded, load] = useState<number>(),
    [left, count] = useState(0),
    [sending, send] = useState<number>(),
    [naming, name] = useState<Take>(),
    [counted, setCounted] = useState(() => Settings.get("vibeCountIn") !== 0);
  const active = useRef(false),
    counting = useRef(0),
    // Where the take sits in the song, once both clocks are running.
    place = useRef<
      { start?: number; beat?: number; revision: string } | undefined
    >(undefined),
    prefix = "Vibe-" + id.replace(/[^a-zA-Z0-9_-]/g, "") + "-";
  const live = useRef({ backing, playing, toggle, song });
  live.current = { backing, playing, toggle, song };
  const audio = (take: number) =>
      new File(Paths.document, prefix + take + ".m4a"),
    notes = (take: number) => new File(Paths.document, prefix + take + ".json");
  function browse() {
    const found = Paths.document
      .list()
      .filter(
        (f): f is File =>
          f instanceof File &&
          f.name.startsWith(prefix) &&
          f.name.endsWith(".m4a"),
      )
      .map((f) => {
        const take = Number(f.name.slice(prefix.length, -4));
        const beside = notes(take);
        return readTake(
          id,
          take,
          beside.exists ? beside.textSync() : undefined,
        );
      });
    list(found.sort((a, b) => b.id - a.id));
    show(true);
  }
  function update(take: Take) {
    try {
      notes(take.id).writeSync(writeTake(take));
      list((all) => all.map((t) => (t.id === take.id ? take : t)));
    } catch (e) {
      Alert.alert("Couldn’t save the change", explain(e));
    }
  }
  async function stop() {
    counting.current++;
    if (!active.current) return;
    active.current = false;
    wait(true);
    try {
      const seconds = recorder.getStatus().durationMillis / 1000;
      await recorder.stop();
      if (live.current.playing) live.current.toggle();
      if (!recorder.uri) throw Error("No recording available.");
      const take = Date.now();
      await new File(recorder.uri).move(audio(take));
      notes(take).writeSync(
        writeTake({
          id: take,
          song: id,
          name: "",
          keep: false,
          seconds,
          ...place.current,
        }),
      );
      feel("success");
      browse();
    } catch (e) {
      Alert.alert("Couldn’t save the take", explain(e));
    } finally {
      await playback().catch(() => {});
      mark(false);
      wait(false);
      busy(false);
    }
  }
  const finish = useRef(stop);
  finish.current = stop;
  useEffect(() => {
    const listener = AppState.addEventListener("change", (next) => {
      if (next === "background") void finish.current();
    });
    return () => {
      listener.remove();
      void finish.current();
    };
  }, []);
  useEffect(() => {
    if (!recording) return;
    const find = placeFinder();
    const timer = setInterval(() => {
      const { player: song, start } = live.current.backing;
      const now = recorder.getStatus();
      if (!song.playing || !now.isRecording) return;
      const at = find(start + song.currentTime, now.durationMillis / 1000);
      if (at === undefined) return;
      place.current = {
        ...place.current!,
        start: at,
        beat: beatAt(live.current.song, at),
      };
      clearInterval(timer);
    }, 100);
    return () => clearInterval(timer);
  }, [recording, recorder]);
  async function start() {
    const token = ++counting.current;
    const canceled = () => token !== counting.current;
    let clicks: ReturnType<typeof click> | undefined;
    wait(true);
    busy(true);
    player.pause();
    try {
      if (!(await requestRecordingPermissionsAsync()).granted)
        throw Error("Allow microphone access in Settings to record a take.");
      await setAudioModeAsync({
        allowsRecording: true,
        playsInSilentMode: true,
      });
      await recorder.prepareToRecordAsync();
      if (counted && !live.current.playing && !canceled()) {
        clicks = click(song, time);
        clicks.play();
        wait(false);
        const began = Date.now();
        for (let i = 0; i < clicks.clicks && !canceled(); i++) {
          count(clicks.clicks - i);
          await sleep(
            Math.max(0, began + (i + 1) * clicks.seconds * 1000 - Date.now()),
          );
        }
        count(0);
      }
      if (canceled()) {
        busy(false);
        await playback().catch(() => {});
        return;
      }
      // With nothing to play along to, the take starts at the playhead.
      place.current = backing.playable
        ? { revision: song.revision }
        : {
            revision: song.revision,
            start: time,
            beat: beatAt(song, time),
          };
      recorder.record();
      active.current = true;
      mark(true);
      if (!live.current.playing) live.current.toggle();
    } catch (e) {
      busy(false);
      await playback().catch(() => {});
      Alert.alert("Couldn’t start recording", explain(e));
    } finally {
      clicks?.remove();
      count(0);
      wait(false);
    }
  }
  function close() {
    player.pause();
    send(undefined);
    show(false);
  }
  function listen(take: Take) {
    if (loaded === take.id && status.playing) return player.pause();
    if (playing) toggle();
    if (loaded !== take.id) {
      player.replace(audio(take.id).uri);
      load(take.id);
    } else if (status.currentTime >= status.duration - 0.05)
      void player.seekTo(0);
    player.play();
  }
  const remove = (take: Take) =>
    Alert.alert("Delete this take?", takeName(take), [
      { text: "Cancel", style: "cancel" },
      {
        text: "Delete",
        style: "destructive",
        onPress: () => {
          if (loaded === take.id) {
            player.pause();
            load(undefined);
          }
          audio(take.id).delete();
          const beside = notes(take.id);
          if (beside.exists) beside.delete();
          browse();
        },
      },
    ]);
  const going = takes.find((take) => take.id === sending);
  return (
    <>
      <Key
        label={
          recording
            ? "Stop recording"
            : left
              ? "Cancel count-in"
              : "Record audio"
        }
        disabled={pending}
        on={recording || left ? stop : start}
        style={{ width: 44, minHeight: 41 }}
      >
        {left ? (
          <Txt weight="bold">{left}</Txt>
        ) : (
          <View
            style={{
              width: 16,
              height: 16,
              borderRadius: recording ? 3 : 8,
              overflow: "hidden",
              backgroundColor: "#f5494e",
            }}
          />
        )}
      </Key>
      {!recording && (
        <Key
          label="Takes"
          on={browse}
          disabled={pending || !!left}
          style={{ paddingHorizontal: 7, minHeight: 41 }}
        >
          <Txt role="caption">Takes</Txt>
        </Key>
      )}
      {recording && (
        <Txt role="micro" color={c.onDanger}>
          REC
        </Txt>
      )}
      <Sheet open={open} close={close}>
        {going ? (
          <Send
            key={going.id}
            take={going}
            song={song}
            time={time}
            save={save}
            audio={() => audio(going.id).base64()}
            back={() => send(undefined)}
            sent={(track) => {
              update({ ...going, sent: track });
              send(undefined);
            }}
          />
        ) : (
          <>
            <View style={s.row}>
              <Txt
                accessibilityRole="header"
                role="headline"
                weight="bold"
                style={s.fill}
              >
                Takes
              </Txt>
              <Key label="Done" on={close}>
                <Txt>Done</Txt>
              </Key>
            </View>
            <Txt color={c.muted} role="caption" style={{ marginVertical: 12 }}>
              Kept on this iPhone until you send them. Wear headphones to keep
              the song out of the microphone.
            </Txt>
            <View style={[s.row, { marginBottom: 12 }]}>
              <Txt style={s.fill}>Count in one bar</Txt>
              <Switch
                accessibilityLabel="Count in one bar"
                value={counted}
                onValueChange={(on) => {
                  setCounted(on);
                  Settings.set({ vibeCountIn: on ? 1 : 0 });
                }}
                trackColor={{ true: c.emerald, false: c.border }}
              />
            </View>
            <ScrollView style={{ maxHeight: 360 }}>
              {!takes.length && <Txt>No takes yet.</Txt>}
              {takes.map((take) => {
                const title = takeName(take),
                  on = loaded === take.id && status.playing;
                return (
                  <View
                    key={take.id}
                    style={[s.row, { gap: 4, marginBottom: 10 }]}
                  >
                    <Key
                      label={(on ? "Pause " : "Play ") + title}
                      active={on}
                      style={{ width: 44, minHeight: 42 }}
                      on={() => listen(take)}
                    >
                      {on ? <IconPause size={21} /> : <IconPlay size={21} />}
                    </Key>
                    <View
                      accessible
                      style={{
                        flex: 1,
                        minHeight: 44,
                        paddingLeft: 6,
                        justifyContent: "center",
                      }}
                    >
                      <Txt numberOfLines={1}>{title}</Txt>
                      <Txt role="caption" color={c.muted} numberOfLines={1}>
                        {take.sent
                          ? "In the song on " + take.sent
                          : takePlace(take, song)}
                      </Txt>
                    </View>
                    {supports("takes") && (
                      <Key
                        label={"Send " + title + " to the song"}
                        emphasis={!take.sent}
                        style={{ minHeight: 42 }}
                        on={() => {
                          player.pause();
                          send(take.id);
                        }}
                      >
                        <Txt role="label" weight="bold">
                          Send
                        </Txt>
                      </Key>
                    )}
                    <IconButton
                      icon={icons.Bookmark}
                      label={(take.keep ? "Unmark " : "Mark ") + title}
                      color={take.keep ? c.warning : c.muted}
                      glyph={21}
                      on={() => update({ ...take, keep: !take.keep })}
                    />
                    <Menu
                      actions={[
                        {
                          id: "name",
                          title: "Rename",
                          icon: IconPencil,
                          on: () => name(take),
                        },
                        {
                          id: "share",
                          title: "Share",
                          icon: IconExternalLink,
                          on: () =>
                            void Share.share({ url: audio(take.id).uri }).catch(
                              (e) => Alert.alert(explain(e)),
                            ),
                        },
                        {
                          id: "delete",
                          title: "Delete",
                          icon: icons.Trash,
                          danger: true,
                          on: () => remove(take),
                        },
                      ]}
                    >
                      {(open) => (
                        <IconButton
                          icon={icons.Ellipsis}
                          label={"More for " + title}
                          on={open}
                        />
                      )}
                    </Menu>
                  </View>
                );
              })}
            </ScrollView>
            {naming && (
              <NameSheet
                title="Name this take"
                label="Take name"
                value={naming.name}
                action="Save"
                empty
                close={() => name(undefined)}
                save={(text) => update({ ...naming, name: text })}
              />
            )}
          </>
        )}
      </Sheet>
    </>
  );
}
