// Adapted from T3 Code mobile ThreadDetailScreen.tsx and ThreadFeed.tsx.
import { supports } from "./connect";
import React, { useEffect, useRef, useState } from "react";
import {
  ActivityIndicator,
  AppState,
  Keyboard,
  KeyboardAvoidingView,
  Platform,
  Pressable,
  ScrollView,
  View,
} from "react-native";
import { usePlayback } from "./Playback";
import { musicalPosition } from "./motion";
import { IconPause, IconPlay } from "./icons";
import { tabular } from "./theme";
import { clockLabel } from "./spoken";
import { useIsFocused } from "@react-navigation/native";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import * as Haptics from "expo-haptics";
import { call } from "./connect";
import { openingText } from "./drafts";
import * as drafts from "./savedDrafts";
import Consent from "./Consent";
import { Parts } from "./Parts";
import { Microphone } from "./Voice";
import Composer, { Floating } from "./Composer";
import { Asks, Fade, Question, Reply, Worked, Working } from "./Feed";
import { icons } from "./icons";
import {
  Txt,
  IconButton,
  EmptyState,
  Notice,
  explain,
  s,
  type Screen,
} from "./ui";
import { c } from "./theme";
import { poll, type Thread } from "./state";
import { ProducerTools, type Choice } from "./ProducerTools";
export default function ThreadScreen({ route, navigation }: Screen<"Thread">) {
  const { id, thread, song } = route.params;
  const [choice, setChoice] = useState<Choice>();
  const context = React.useMemo(
    () => ({
      id,
      thread,
      revision: route.params.item.revision,
      duration: route.params.duration,
      jump: (focusTrack: number) =>
        navigation.popTo("Song", { ...route.params.item, focusTrack }),
    }),
    [id, thread, navigation, route.params],
  );
  const focused = useIsFocused(),
    insets = useSafeAreaInsets();
  const [active, setActive] = useState(AppState.currentState !== "background"),
    [state, set] = useState<Thread>(),
    [version, bump] = useState(0);
  const [audio, attach] = useState<string>();
  const [draft, type] = useState(() =>
      openingText(drafts.read(id, thread), route.params.draft),
    ),
    [sending, wait] = useState(false),
    [error, fail] = useState(""),
    [network, offline] = useState(""),
    [dock, measure] = useState(96),
    [typing, keyboard] = useState(false);
  useEffect(() => {
    // A mention nobody wrote around isn't worth keeping.
    drafts.write(id, thread, draft === route.params.draft ? "" : draft);
  }, [id, thread, draft, route.params.draft]);
  const [away, mark] = useState(false),
    scroll = useRef<React.ComponentRef<typeof ScrollView>>(null),
    previous = useRef<Thread | undefined>(undefined);
  useEffect(() => {
    const sub = AppState.addEventListener("change", (v) =>
      setActive(v === "active"),
    );
    return () => sub.remove();
  }, []);
  useEffect(() => {
    const subs = [
      Keyboard.addListener("keyboardWillShow", () => keyboard(true)),
      Keyboard.addListener("keyboardWillHide", () => keyboard(false)),
    ];
    return () => subs.forEach((sub) => sub.remove());
  }, []);
  useEffect(() => {
    if (!focused || !active || !thread) return;
    let alive = true,
      timer: ReturnType<typeof setTimeout>;
    async function load() {
      try {
        const result = await call<{ thread: Thread }>({
          type: "producer.thread",
          id,
          thread,
        });
        if (!alive) return;
        const next = result.thread;
        if (previous.current?.busy && !next.busy)
          void Haptics.notificationAsync(
            Haptics.NotificationFeedbackType.Success,
          ).catch(() => {});
        previous.current = next;
        set((old) => {
          if (!old) return next;
          const turns = next.turns.map((turn, i) =>
            JSON.stringify(old.turns[i]) === JSON.stringify(turn)
              ? old.turns[i]
              : turn,
          );
          return { ...next, turns };
        });
        offline("");
      } catch (e) {
        if (alive) offline(explain(e));
      }
      if (alive) timer = setTimeout(load, poll(previous.current, true));
    }
    void load();
    return () => {
      alive = false;
      clearTimeout(timer);
    };
  }, [active, focused, thread, id, version]);
  async function reply(text: string) {
    if (sending || !text.trim()) return;
    wait(true);
    fail("");
    try {
      await call({ type: "producer.answer", id, thread, text: text.trim() });
      type("");
      set((x) => x && { ...x, question: null });
    } catch (e) {
      fail(explain(e));
    } finally {
      wait(false);
      bump((x) => x + 1);
    }
  }
  async function action(kind: "send" | "stop") {
    if (sending) return;
    if (kind === "send" && state?.question) return reply(draft);
    wait(true);
    fail("");
    try {
      if (kind === "send") {
        const result = await call<{ thread: string }>({
          type: "producer.send",
          id,
          thread,
          text: draft.trim() || "Listen to this recording.",
          recording: audio,
          choice: state?.busy ? undefined : choice,
          history: "share", // Older hosts need this explicit value.
        });
        void Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Light).catch(
          () => {},
        );
        type("");
        drafts.write(id, thread, "");
        attach(undefined);
        mark(false);
        scroll.current?.scrollToEnd();
        if (!thread) {
          if (navigation.isFocused())
            navigation.replace("Thread", {
              id,
              thread: result.thread,
              title: draft.trim().slice(0, 40) || "Recording",
              song,
              item: route.params.item,
              duration: route.params.duration,
            });
          return;
        }
      } else
        await call({
          type: "producer." + kind,
          id,
          thread,
        });
    } catch (e) {
      fail(explain(e));
    } finally {
      wait(false);
      bump((x) => x + 1);
    }
  }
  useEffect(() => {
    // Keep the end of the thread above a composer that grew.
    if (!away) scroll.current?.scrollToEnd({ animated: false });
  }, [dock]);
  const message = error || state?.error;
  const playback = usePlayback();
  const activeSong =
    playback.song && playback.song.id === id ? playback.song : null;
  const [barWidth, setBarWidth] = useState(1);
  const pos = activeSong ? musicalPosition(activeSong, playback.time) : null;
  const insertContext = (snippet: string) =>
    type((t) => (t.trimEnd() ? t.trimEnd() + " " : "") + snippet + " ");
  return (
    <KeyboardAvoidingView
      style={s.fill}
      behavior={Platform.OS === "ios" ? "padding" : undefined}
      keyboardVerticalOffset={insets.top + 44}
    >
      <View style={s.fill}>
        {activeSong && (
          <View
            style={{
              marginHorizontal: 10,
              marginTop: 4,
              marginBottom: 4,
              backgroundColor: c.card,
              borderWidth: 1,
              borderColor: c.border,
              borderRadius: 12,
              paddingHorizontal: 10,
              paddingVertical: 8,
              gap: 8,
            }}
          >
            <View style={[s.row, { gap: 10 }]}>
              <Pressable
                accessibilityRole="button"
                accessibilityLabel={
                  playback.playing ? "Pause song" : "Play song"
                }
                onPress={playback.toggle}
                style={{
                  width: 44,
                  height: 44,
                  borderRadius: 22,
                  backgroundColor: playback.playing ? c.primary : c.subtle,
                  alignItems: "center",
                  justifyContent: "center",
                }}
              >
                {playback.playing || playback.pending ? (
                  <IconPause size={18} color={c.onPrimary} />
                ) : (
                  <IconPlay size={18} color={c.foreground} />
                )}
              </Pressable>
              <View style={{ flex: 1, gap: 4 }}>
                <View style={[s.row, { justifyContent: "space-between" }]}>
                  <Txt role="caption" weight="bold" style={tabular}>
                    {pos
                      ? `Bar ${pos.bar}.${pos.unit} · ${Math.floor(playback.time / 60)}:${String(Math.floor(playback.time % 60)).padStart(2, "0")} / ${Math.floor(activeSong.duration / 60)}:${String(Math.floor(activeSong.duration % 60)).padStart(2, "0")}`
                      : activeSong.name}
                  </Txt>
                  <Txt role="micro" color={c.muted} style={tabular}>
                    {`${Math.round(activeSong.bpm)} BPM · ${activeSong.key}`}
                  </Txt>
                </View>
                <Pressable
                  accessibilityRole="adjustable"
                  accessibilityLabel="Playhead"
                  accessibilityValue={{
                    text:
                      clockLabel(playback.time) +
                      " of " +
                      clockLabel(activeSong.duration),
                  }}
                  accessibilityActions={[
                    { name: "increment" },
                    { name: "decrement" },
                  ]}
                  onAccessibilityAction={(e) =>
                    playback.seek(
                      playback.time +
                        (e.nativeEvent.actionName === "increment" ? 5 : -5),
                    )
                  }
                  onLayout={(e) =>
                    setBarWidth(Math.max(1, e.nativeEvent.layout.width))
                  }
                  onPress={(e) => {
                    const ratio = Math.max(
                      0,
                      Math.min(1, e.nativeEvent.locationX / barWidth),
                    );
                    playback.seek(ratio * activeSong.duration);
                  }}
                  style={{
                    // A full-size target that reaches into the space around it.
                    height: 44,
                    marginTop: -12,
                    marginBottom: -10,
                    justifyContent: "center",
                  }}
                >
                  <View
                    style={{
                      height: 5,
                      borderRadius: 3,
                      backgroundColor: c.subtle,
                      overflow: "hidden",
                    }}
                  >
                    <View
                      style={{
                        height: 5,
                        width: `${Math.max(0, Math.min(1, playback.time / Math.max(0.01, activeSong.duration))) * 100}%`,
                        backgroundColor: c.primary,
                      }}
                    />
                  </View>
                </Pressable>
              </View>
            </View>
            <ScrollView
              horizontal
              showsHorizontalScrollIndicator={false}
              contentContainerStyle={{ gap: 6 }}
            >
              {pos && (
                <Chip
                  bold
                  label={`Mention bar ${pos.bar}`}
                  text={`+ Bar ${pos.bar}`}
                  on={() => insertContext(`at bar ${pos.bar}`)}
                />
              )}
              {activeSong.tracks.slice(0, 8).map((track, ti) => (
                <Chip
                  key={ti}
                  label={"Mention " + track.name}
                  text={`@${track.name}`}
                  on={() => insertContext(`@${track.name} (track ID ${ti})`)}
                  hold={() => context.jump(ti)}
                />
              ))}
            </ScrollView>
          </View>
        )}
        <ScrollView
          ref={scroll}
          style={s.fill}
          keyboardDismissMode="interactive"
          keyboardShouldPersistTaps="handled"
          contentContainerStyle={{
            flexGrow: 1,
            paddingHorizontal: 13,
            paddingTop: 12,
            paddingBottom: dock + 12,
            gap: 14,
          }}
          scrollIndicatorInsets={{ bottom: dock }}
          scrollEventThrottle={64}
          onScroll={({ nativeEvent: e }) =>
            mark(
              e.contentSize.height -
                e.layoutMeasurement.height -
                e.contentOffset.y >
                90,
            )
          }
          onContentSizeChange={() => {
            if (!away) scroll.current?.scrollToEnd({ animated: false });
          }}
        >
          {!thread && (
            <View style={{ flex: 1, justifyContent: "center" }}>
              <EmptyState
                title="What should Producer work on?"
                detail="Ask about the mix or describe a change. Edits land in the song as Producer works."
              >
                <Consent />
              </EmptyState>
            </View>
          )}
          {!!thread && !state && !network && (
            <View style={{ flex: 1, justifyContent: "center" }}>
              <ActivityIndicator color={c.muted} />
            </View>
          )}
          {state?.turns.map((turn, i) => (
            <Message key={i} turn={turn} context={context} />
          ))}
          {state?.busy && !!state.live?.question && (
            <Question
              turn={{
                question: state.live.question,
                attachments: state.live.attachments,
              }}
            />
          )}
          {state?.busy && <Working state={state} />}
          {!!state?.question && (
            <Asks
              question={state.question}
              answer={(text) => void reply(text)}
            />
          )}
        </ScrollView>
        <View
          pointerEvents="box-none"
          onLayout={(e) => measure(e.nativeEvent.layout.height)}
          style={{
            position: "absolute",
            left: 0,
            right: 0,
            bottom: 0,
            paddingHorizontal: 12,
            paddingTop: 8,
            paddingBottom: typing ? 8 : Math.max(12, insets.bottom),
          }}
        >
          <Floating
            offline={network}
            queue={state?.queue ?? []}
            change={
              supports("queue") && thread
                ? async (was, now) => {
                    await call({
                      type: "producer.queue",
                      id,
                      thread,
                      was,
                      now,
                    });
                    set((x) => x && { ...x, queue: now.map((q) => q.text) });
                    bump((x) => x + 1);
                  }
                : undefined
            }
            away={away}
            scroll={() => scroll.current?.scrollToEnd()}
          />
          {!!message && (
            <View style={{ marginBottom: 8 }}>
              <Notice message={message} />
            </View>
          )}
          <View>
            <View
              pointerEvents="none"
              style={{
                position: "absolute",
                left: -12,
                right: -12,
                top: -12,
                bottom: -Math.max(12, insets.bottom),
              }}
            >
              <Fade color={c.screen} />
            </View>
            <ProducerTools
              id={id}
              thread={thread}
              choice={choice}
              setChoice={setChoice}
              busy={!!state?.busy || sending}
              insert={(v) =>
                type((t) => (t.trimEnd() ? t.trimEnd() + " " : "") + v + " ")
              }
            />
            {audio && (
              <View style={s.row}>
                <Txt style={s.fill}>Recording.wav · attached</Txt>
                <IconButton
                  icon={icons.X}
                  label="Remove recording"
                  disabled={sending}
                  on={() => attach(undefined)}
                />
              </View>
            )}
            <Composer
              attached={!!audio && !state?.question}
              mic={
                Platform.OS === "ios" &&
                supports("voice") &&
                !state?.busy &&
                !state?.question &&
                !audio && (
                  <Microphone
                    disabled={sending}
                    attach={attach}
                    insert={(text) =>
                      type((t) => [t.trimEnd(), text].filter(Boolean).join(" "))
                    }
                  />
                )
              }
              draft={draft}
              change={type}
              busy={!!state?.busy}
              asked={!!state?.question}
              sending={
                sending || (!!audio && !!(state?.busy || state?.question))
              }
              send={() => action("send")}
              stop={() => action("stop")}
            />
          </View>
        </View>
      </View>
    </KeyboardAvoidingView>
  );
}

function Chip({
  label,
  text,
  on,
  hold,
  bold = false,
}: {
  label: string;
  text: string;
  on: () => void;
  hold?: () => void;
  bold?: boolean;
}) {
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={label}
      onPress={on}
      onLongPress={hold}
      style={{ minHeight: 44, minWidth: 44, justifyContent: "center" }}
    >
      <View
        style={{
          paddingHorizontal: 10,
          paddingVertical: 5,
          borderRadius: 999,
          backgroundColor: c.subtle,
          borderWidth: 1,
          borderColor: c.border,
        }}
      >
        <Txt
          role="micro"
          numberOfLines={1}
          weight={bold ? "bold" : undefined}
          color={bold ? c.primary : c.foreground}
        >
          {text}
        </Txt>
      </View>
    </Pressable>
  );
}
const Message = React.memo(function Message({
  turn,
  context,
}: {
  turn: Thread["turns"][number];
  context: React.ComponentProps<typeof Parts>["context"];
}) {
  return (
    <View style={{ gap: 10 }}>
      <View>
        <Question turn={turn} />
        {!!turn.answer && <Worked turn={turn} />}
      </View>
      {!!turn.answer && (
        <Reply text={turn.answer} parts={turn.parts} jump={context.jump} />
      )}
      <Parts context={context} parts={turn.parts} summary={turn.summary} />
    </View>
  );
});
