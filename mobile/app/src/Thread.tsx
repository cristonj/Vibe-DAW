// Adapted from T3 Code mobile ThreadDetailScreen.tsx and ThreadFeed.tsx.
import React, { useEffect, useRef, useState } from "react";
import {
  ActivityIndicator,
  AppState,
  Keyboard,
  KeyboardAvoidingView,
  Platform,
  ScrollView,
  View,
} from "react-native";
import { useIsFocused } from "@react-navigation/native";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import * as Haptics from "expo-haptics";
import { call, consented, giveConsent } from "./connect";
import { Parts } from "./Parts";
import Composer, { Floating } from "./Composer";
import Consent from "./Consent";
import { Approval, Fade, Question, Reply, Worked, Working } from "./Feed";
import { EmptyState, Notice, explain, s, type Screen } from "./ui";
import { c } from "./theme";
import { poll, type Thread } from "./state";
import { ProducerTools, type Choice } from "./ProducerTools";
export default function ThreadScreen({ route, navigation }: Screen<"Thread">) {
  const { id, thread, song } = route.params;
  const [choice, setChoice] = useState<Choice>();
  const context = {
    id,
    thread,
    revision: route.params.item.revision,
    duration: route.params.duration,
    jump: (focusTrack: number) =>
      navigation.popTo("Song", { ...route.params.item, focusTrack }),
  };
  const focused = useIsFocused(),
    insets = useSafeAreaInsets();
  const [active, setActive] = useState(AppState.currentState !== "background"),
    [state, set] = useState<Thread>(),
    [version, bump] = useState(0);
  const [draft, type] = useState(route.params.draft ?? ""),
    [sending, wait] = useState(false),
    [error, fail] = useState(""),
    [network, offline] = useState(""),
    [asking, ask] = useState(false),
    [dock, measure] = useState(96),
    [typing, keyboard] = useState(false);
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
        set(next);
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
  async function action(kind: "send" | "stop" | "decide", keep?: boolean) {
    if (sending) return;
    if (kind === "send" && !consented()) {
      Keyboard.dismiss();
      return ask(true);
    }
    wait(true);
    fail("");
    try {
      if (kind === "send") {
        const result = await call<{ thread: string }>({
          type: "producer.send",
          id,
          thread,
          text: draft.trim(),
          choice: state?.busy ? undefined : choice,
        });
        void Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Light).catch(
          () => {},
        );
        type("");
        mark(false);
        scroll.current?.scrollToEnd();
        if (!thread) {
          if (navigation.isFocused())
            navigation.replace("Thread", {
              id,
              thread: result.thread,
              title: draft.trim().slice(0, 40),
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
          // The proposal on screen, so a newer one can't be kept by mistake.
          ...(kind === "decide" && { keep, proposal: state?.pending?.id }),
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
  return (
    <KeyboardAvoidingView
      style={s.fill}
      behavior={Platform.OS === "ios" ? "padding" : undefined}
      keyboardVerticalOffset={insets.top + 44}
    >
      <View style={s.fill}>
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
                detail="Ask about the mix or describe a change. You can review edits here."
              />
            </View>
          )}
          {!!thread && !state && !network && (
            <View style={{ flex: 1, justifyContent: "center" }}>
              <ActivityIndicator color={c.muted} />
            </View>
          )}
          {state?.turns.map((turn, i) => (
            <View key={i} style={{ gap: 10 }}>
              <View>
                <Question turn={turn} />
                <Worked turn={turn} />
              </View>
              {!!turn.answer && (
                <Reply
                  text={turn.answer}
                  parts={
                    state.pending && i === state.turns.length - 1
                      ? [...(turn.parts ?? []), ...(state.pending.parts ?? [])]
                      : turn.parts
                  }
                  jump={context.jump}
                />
              )}
              <Parts context={context} parts={turn.parts} />
            </View>
          ))}
          {state?.busy && <Working state={state} />}
          {state?.pending && (
            <Approval
              key={state.pending.id}
              pending={state.pending}
              disabled={sending}
              decide={(keep) => action("decide", keep)}
            >
              <Parts
                context={context}
                parts={state.pending.parts}
                proposal={state.pending.id}
              />
            </Approval>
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
            <Composer
              draft={draft}
              change={type}
              busy={!!state?.busy}
              sending={sending}
              send={() => action("send")}
              stop={() => action("stop")}
            />
          </View>
        </View>
      </View>
      <Consent
        open={asking}
        close={() => ask(false)}
        accept={() => {
          giveConsent();
          ask(false);
          void action("send");
        }}
      />
    </KeyboardAvoidingView>
  );
}
