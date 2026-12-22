import { icons } from "./icons";
import React, { useEffect, useRef, useState } from "react";
import { Alert, AppState, ScrollView, Share, Text, View } from "react-native";
import {
  useAudioPlayer,
  useAudioPlayerStatus,
  useAudioRecorder,
  RecordingPresets,
  requestRecordingPermissionsAsync,
  setAudioModeAsync,
} from "expo-audio";
import { File, Paths } from "expo-file-system";
import { Key, Drift, feel } from "./Hardware";
import { Txt, Sheet, s, explain } from "./ui";
import { c } from "./theme";

type Props = {
  id: string;
  busy: (value: boolean) => void;
  playing: boolean;
  toggle: () => void;
};
const playback = () =>
  setAudioModeAsync({ allowsRecording: false, playsInSilentMode: true });
export default function Takes({ id, busy, playing, toggle }: Props) {
  const recorder = useAudioRecorder(RecordingPresets.HIGH_QUALITY);
  const player = useAudioPlayer(null);
  const status = useAudioPlayerStatus(player);
  const [recording, mark] = useState(false),
    [pending, wait] = useState(false),
    [open, show] = useState(false),
    [files, list] = useState<File[]>([]);
  const active = useRef(false),
    prefix = "Vibe-" + id.replace(/[^a-zA-Z0-9_-]/g, "") + "-";
  function browse() {
    const takes = Paths.document
      .list()
      .filter(
        (f): f is File =>
          f instanceof File &&
          f.name.startsWith(prefix) &&
          f.name.endsWith(".m4a"),
      );
    list(takes.sort((a, b) => b.name.localeCompare(a.name)));
    show(true);
  }
  async function stop() {
    if (!active.current) return;
    active.current = false;
    wait(true);
    try {
      await recorder.stop();
      if (playing) toggle();
      if (!recorder.uri) throw Error("No recording available.");
      const target = new File(Paths.document, prefix + Date.now() + ".m4a");
      await new File(recorder.uri).move(target);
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
      if (active.current) void finish.current();
    };
  }, []);
  async function start() {
    wait(true);
    busy(true);
    try {
      if (!(await requestRecordingPermissionsAsync()).granted)
        throw Error("Allow microphone access in Settings to record a take.");
      await setAudioModeAsync({
        allowsRecording: true,
        playsInSilentMode: true,
      });
      await recorder.prepareToRecordAsync();
      recorder.record();
      active.current = true;
      mark(true);
      if (!playing) toggle();
    } catch (e) {
      busy(false);
      await playback().catch(() => {});
      Alert.alert("Couldn’t start recording", explain(e));
    } finally {
      wait(false);
    }
  }
  function close() {
    player.pause();
    show(false);
  }
  return (
    <>
      <Key
        label={recording ? "Stop recording" : "Record audio"}
        disabled={pending}
        on={recording ? stop : start}
        style={{ width: 44, minHeight: 41 }}
      >
        <View
          style={{
            width: 16,
            height: 16,
            borderRadius: recording ? 3 : 8,
            overflow: "hidden",
            backgroundColor: "#f5494e",
          }}
        >
          {!recording && <Drift />}
        </View>
      </Key>
      {!recording && (
        <Key
          label="Takes"
          on={browse}
          disabled={pending}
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
          the microphone.
        </Txt>
        <ScrollView style={{ maxHeight: 320 }}>
          {!files.length && <Txt>No takes yet.</Txt>}
          {files.map((f) => (
            <View key={f.uri} style={[s.row, { gap: 6, marginBottom: 12 }]}>
              <Text style={{ flex: 1, color: c.foreground }}>
                {new Date(
                  Number(f.name.slice(prefix.length, -4)),
                ).toLocaleString()}
              </Text>
              <Key
                label="Listen"
                on={() => {
                  if (playing) toggle();
                  if (status.playing) {
                    player.pause();
                    return;
                  }
                  player.replace(f.uri);
                  player.play();
                }}
              >
                <Txt role="caption">{status.playing ? "Stop" : "Listen"}</Txt>
              </Key>
              <Key
                label="Share"
                on={() =>
                  void Share.share({ url: f.uri }).catch((e) =>
                    Alert.alert(explain(e)),
                  )
                }
              >
                <Txt role="caption">Share</Txt>
              </Key>
              <Key
                label="Delete take"
                on={() =>
                  Alert.alert("Delete this take?", undefined, [
                    { text: "Cancel", style: "cancel" },
                    {
                      text: "Delete",
                      style: "destructive",
                      onPress: () => {
                        player.pause();
                        f.delete();
                        browse();
                      },
                    },
                  ])
                }
              >
                <icons.Trash size={21} color={c.foreground} />
              </Key>
            </View>
          ))}
        </ScrollView>
      </Sheet>
    </>
  );
}
