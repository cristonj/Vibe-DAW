import React, { useEffect, useRef, useState } from "react";
import { AppState, Keyboard, ScrollView } from "react-native";
import {
  IOSOutputFormat,
  RecordingPresets,
  requestRecordingPermissionsAsync,
  setAudioModeAsync,
  useAudioRecorder,
} from "expo-audio";
import { File } from "expo-file-system";
import { call } from "./connect";
import { icons } from "./icons";
import { speechProgress, type Song, type SongEdit } from "./state";
import { Button, IconButton, Notice, Sheet, Txt, explain } from "./ui";
import { c } from "./theme";

type Input =
  { recording: string } | { id: string; revision: string; track: number };
type Status = {
  stage: "preparing" | "downloading" | "listening" | "done";
  progress?: number;
  text?: string;
};
function release(job: string) {
  void call({ type: "speech.cancel", job }).catch(() => {});
}
function useSpeech() {
  const active = useRef<{ job?: string } | undefined>(undefined),
    [status, show] = useState(""),
    [error, fail] = useState("");
  function cancel() {
    const job = active.current?.job;
    active.current = undefined;
    if (job) release(job);
  }
  useEffect(() => cancel, []);
  async function start(
    input: Input,
    done: (job: string, text: string) => Promise<void>,
  ) {
    const token: { job?: string } = {};
    active.current = token;
    show("recording" in input ? "Sending to computer…" : "Preparing vocal…");
    fail("");
    try {
      const { job } = await call<{ job: string }>({
        type: "speech.start",
        ...input,
      });
      token.job = job;
      if (active.current !== token) return release(job);
      for (;;) {
        const r = await call<Status>({ type: "speech.status", job });
        if (active.current !== token) return;
        if (r.stage === "done") {
          show("Saving…");
          await done(job, r.text ?? "");
          return;
        }
        show(speechProgress(r.stage, r.progress));
        await new Promise((resolve) => setTimeout(resolve, 650));
        if (active.current !== token) return;
      }
    } catch (e) {
      if (active.current === token) fail(explain(e));
    } finally {
      if (active.current === token) {
        cancel();
        show("");
      }
    }
  }
  function reset() {
    cancel();
    fail("");
    show("");
  }
  return { status, start, reset, error, fail };
}
const info =
  "Your computer transcribes locally. The first use downloads a speech model.";
export function Vocal({
  song,
  save,
}: {
  song: Song;
  save: (edit: SongEdit) => Promise<void>;
}) {
  const [open, set] = useState(false),
    speech = useSpeech();
  const vocals = song.tracks
    .map((t, track) => ({ ...t, track }))
    .filter((t) => t.kind === "audio" && t.clips.length);
  if (!vocals.length) return null;
  function close() {
    if (speech.status === "Saving…") return;
    speech.reset();
    set(false);
  }
  return (
    <>
      <Button
        label="Write lyrics from vocal"
        icon={icons.Mic}
        on={() => set(true)}
      />
      <Sheet open={open} locked={speech.status === "Saving…"} close={close}>
        <ScrollView contentContainerStyle={{ gap: 14 }}>
          <Txt role="title" weight="bold">
            Write lyrics from vocal
          </Txt>
          <Txt color={c.muted}>
            {info} Choose an isolated voice. Existing lines stay intact.
          </Txt>
          {!!speech.error && <Notice message={speech.error} />}
          {speech.status ? (
            <Txt accessibilityLiveRegion="polite">{speech.status}</Txt>
          ) : (
            vocals.map((t) => (
              <Button
                full
                key={t.track}
                label={t.name}
                on={() =>
                  void speech.start(
                    { id: song.id, revision: song.revision, track: t.track },
                    async (job) => {
                      await save({ kind: "heard", job });
                      set(false);
                    },
                  )
                }
              />
            ))
          )}
          <Button
            full
            label="Cancel"
            disabled={speech.status === "Saving…"}
            on={close}
          />
        </ScrollView>
      </Sheet>
    </>
  );
}

const pcm = {
  ...RecordingPresets.HIGH_QUALITY,
  extension: ".wav",
  sampleRate: 24000,
  numberOfChannels: 1,
  ios: {
    ...RecordingPresets.HIGH_QUALITY.ios,
    outputFormat: IOSOutputFormat.LINEARPCM,
  },
};
type Mode = "attach" | "dictate";
const playback = () =>
  setAudioModeAsync({ allowsRecording: false, playsInSilentMode: true }).catch(
    () => {},
  );
export function Microphone({
  disabled,
  attach,
  insert,
}: {
  disabled: boolean;
  attach: (audio: string) => void;
  insert: (text: string) => void;
}) {
  const recorder = useAudioRecorder(pcm),
    speech = useSpeech();
  const [open, set] = useState(false),
    [mode, choose] = useState<Mode>(),
    [seconds, tick] = useState(0),
    [busy, wait] = useState(false);
  const run = useRef(0),
    live = useRef(false),
    retry = useRef<string | undefined>(undefined);
  function remove(uri: string | null) {
    if (!uri) return;
    try {
      const file = new File(uri);
      if (file.exists) file.delete();
    } catch {
      /* The cache may have been cleared. */
    }
  }
  async function stop(discard = true) {
    if (!live.current) return;
    live.current = false;
    const uri = recorder.uri;
    try {
      await recorder.stop();
    } finally {
      if (discard) remove(uri);
      await playback();
    }
  }
  function close() {
    run.current++;
    void stop().catch(() => {});
    speech.reset();
    retry.current = undefined;
    choose(undefined);
    wait(false);
    set(false);
  }
  useEffect(() => {
    const event = AppState.addEventListener("change", (state) => {
      if (state === "background" && live.current) close();
    });
    return () => {
      event.remove();
      run.current++;
      void stop().catch(() => {});
    };
  }, []);
  async function begin(kind: Mode) {
    const token = ++run.current;
    wait(true);
    speech.reset();
    retry.current = undefined;
    try {
      if (!(await requestRecordingPermissionsAsync()).granted)
        throw Error("Allow microphone access in Settings.");
      if (token !== run.current) return;
      await setAudioModeAsync({
        allowsRecording: true,
        playsInSilentMode: true,
      });
      if (token !== run.current) return void playback();
      await recorder.prepareToRecordAsync();
      live.current = true;
      if (token !== run.current) return void stop().catch(() => {});
      recorder.record({ forDuration: kind === "attach" ? 30 : 90 });
      tick(0);
      choose(kind);
    } catch (e) {
      await stop().catch(() => {});
      await playback();
      if (token === run.current) speech.fail(explain(e));
    } finally {
      if (token === run.current) wait(false);
    }
  }
  function transcribe(recording: string) {
    retry.current = recording;
    void speech.start({ recording }, async (_, text) => {
      if (!text.trim()) throw Error("No speech detected. Try again.");
      insert(text.trim());
      close();
    });
  }
  async function finish() {
    if (!live.current) return;
    const token = run.current;
    wait(true);
    choose(undefined);
    const uri = recorder.uri;
    try {
      await stop(false);
      if (!uri) throw Error("No audio recorded.");
      const file = new File(uri);
      if (!file.size) throw Error("No audio recorded.");
      if (file.size > 4500000)
        throw Error("Recording too long. Try a shorter take.");
      const audio = await file.base64();
      if (token !== run.current) return;
      if (mode === "attach") {
        attach(audio);
        close();
      } else transcribe(audio);
    } catch (e) {
      if (token === run.current) speech.fail(explain(e));
    } finally {
      remove(uri);
      if (token === run.current) wait(false);
    }
  }
  useEffect(() => {
    if (!mode) return;
    const start = Date.now(),
      timer = setInterval(() => {
        const n = Math.floor((Date.now() - start) / 1000);
        tick(n);
        if (n >= (mode === "attach" ? 30 : 90)) void finish();
      }, 250);
    return () => clearInterval(timer);
  }, [mode]);
  return (
    <>
      <IconButton
        icon={icons.Mic}
        glyph={21}
        label="Record or dictate"
        disabled={disabled}
        on={() => {
          Keyboard.dismiss();
          set(true);
        }}
      />
      <Sheet open={open} close={close}>
        <ScrollView contentContainerStyle={{ gap: 14 }}>
          <Txt role="title" weight="bold">
            {mode
              ? "Recording · " +
                seconds +
                "s / " +
                (mode === "attach" ? 30 : 90) +
                "s"
              : "Microphone"}
          </Txt>
          {!!speech.error && <Notice message={speech.error} />}
          {mode ? (
            <Button
              light
              full
              label={mode === "attach" ? "Attach recording" : "Transcribe"}
              on={finish}
            />
          ) : busy || speech.status ? (
            <Txt accessibilityLiveRegion="polite">
              {speech.status || "Preparing…"}
            </Txt>
          ) : (
            <>
              {!!retry.current && (
                <Button
                  full
                  light
                  label="Retry transcription"
                  on={() => transcribe(retry.current!)}
                />
              )}
              <Button
                full
                label="Record audio file"
                on={() => begin("attach")}
              />
              <Txt role="footnote" color={c.muted}>
                Attach up to 30 seconds. Send shares the file with the selected
                AI provider.
              </Txt>
              <Button
                full
                label="Dictate message"
                on={() => begin("dictate")}
              />
              <Txt role="footnote" color={c.muted}>
                {info} Edit the text before sending.
              </Txt>
            </>
          )}
          <Button full label="Cancel" on={close} />
        </ScrollView>
      </Sheet>
    </>
  );
}
