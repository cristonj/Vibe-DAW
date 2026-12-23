import { icons, IconPause, IconPlay } from "./icons";
import React, { useEffect, useRef, useState } from "react";
import {
  Alert,
  AppState,
  Pressable,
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
  countIn,
  placeFinder,
  readTake,
  takeName,
  takePlace,
  writeTake,
  type Take,
} from "./takeNotes";
import type { Song } from "./state";
import { Txt, Sheet, s, explain } from "./ui";
import { c } from "./theme";

type Props = {
  song: Song;
  time: number;
  busy: (value: boolean) => void;
  playing: boolean;
  toggle: () => void;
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
export default function Takes({ song, time, busy, playing, toggle }: Props) {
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
    [counted, setCounted] = useState(() => Settings.get("vibeCountIn") !== 0);
  const active = useRef(false),
    counting = useRef(0),
    // Where the take sits in the song, once both clocks are running.
    place = useRef<{ start?: number; revision: string } | undefined>(undefined),
    prefix = "Vibe-" + id.replace(/[^a-zA-Z0-9_-]/g, "") + "-";
  const live = useRef({ backing, playing, toggle });
  live.current = { backing, playing, toggle };
  const audio = (take: number) =>
      new File(Paths.document, prefix + take + ".m4a"),
    notes = (take: number) =>
      new File(Paths.document, prefix + take + ".json");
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
        return readTake(id, take, beside.exists ? beside.textSync() : undefined);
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
      await recorder.stop();
      if (live.current.playing) live.current.toggle();
      if (!recorder.uri) throw Error("No recording available.");
      const take = Date.now();
      await new File(recorder.uri).move(audio(take));
      notes(take).writeSync(
        writeTake({ id: take, song: id, name: "", keep: false, ...place.current }),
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
      place.current = { ...place.current!, start: at };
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
      place.current = { revision: song.revision };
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
  const rename = (take: Take) =>
    Alert.prompt(
      "Name this take",
      undefined,
      (name) => update({ ...take, name: name.trim().slice(0, 80) }),
      "plain-text",
      take.name,
    );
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
        <View style={s.row}>
          <Txt role="headline" style={s.fill}>
            Vocal takes
          </Txt>
          <Key label="Done" on={close}>
            <Txt>Done</Txt>
          </Key>
        </View>
        <Txt color={c.muted} role="caption" style={{ marginVertical: 12 }}>
          Saved on this iPhone. Wear headphones to keep the backing track out of
          the microphone. Positions are approximate, especially with Bluetooth.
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
        <ScrollView style={{ maxHeight: 320 }}>
          {!takes.length && <Txt>No takes yet.</Txt>}
          {takes.map((take) => {
            const name = takeName(take),
              on = loaded === take.id && status.playing;
            return (
              <View
                key={take.id}
                style={[s.row, { gap: 6, marginBottom: 12 }]}
              >
                <Pressable
                  accessibilityRole="button"
                  accessibilityLabel={"Rename " + name}
                  onPress={() => rename(take)}
                  style={{ flex: 1, minHeight: 44, justifyContent: "center" }}
                >
                  <Txt numberOfLines={1}>{name}</Txt>
                  <Txt role="caption" color={c.muted} numberOfLines={1}>
                    {takePlace(take, song)}
                  </Txt>
                </Pressable>
                <Key
                  label={"Keep " + name}
                  active={take.keep}
                  on={() => update({ ...take, keep: !take.keep })}
                >
                  <icons.Bookmark
                    size={21}
                    color={take.keep ? c.warning : c.muted}
                  />
                </Key>
                <Key
                  label={(on ? "Pause " : "Play ") + name}
                  on={() => listen(take)}
                >
                  {on ? <IconPause size={21} /> : <IconPlay size={21} />}
                </Key>
                <Key
                  label={"Share " + name}
                  on={() =>
                    void Share.share({ url: audio(take.id).uri }).catch((e) =>
                      Alert.alert(explain(e)),
                    )
                  }
                >
                  <Txt role="caption">Share</Txt>
                </Key>
                <Key
                  label={"Delete " + name}
                  on={() =>
                    Alert.alert("Delete this take?", name, [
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
                    ])
                  }
                >
                  <icons.Trash size={21} color={c.foreground} />
                </Key>
              </View>
            );
          })}
        </ScrollView>
      </Sheet>
    </>
  );
}
