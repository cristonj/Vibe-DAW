// Message rendering. Adapted from T3 Code mobile ThreadFeed.tsx, thread-work-log.tsx,
// work-log-layout.tsx, CollapsibleUserMessageBody.tsx, PendingApprovalCard.tsx and
// native/CodeBlockFrame.tsx. See THIRD_PARTY.md.
import React, { memo, useEffect, useRef, useState } from "react";
import {
  Animated,
  Platform,
  Pressable,
  ScrollView,
  Text,
  View,
} from "react-native";
import * as Clipboard from "expo-clipboard";
import * as Haptics from "expo-haptics";
import Markdown, { type RenderRules } from "react-native-markdown-display";
import Svg, { Defs, LinearGradient, Rect, Stop } from "react-native-svg";
import { Button, IconButton, Txt } from "./ui";
import { c, font, tabular, type } from "./theme";
import Shimmer, { useReducedMotion } from "./Shimmer";
import type { Thread, Turn, Part } from "./state";
import {
  IconBrain,
  IconCheck,
  IconChevronRight,
  IconCopy,
  icons,
  type Icon,
} from "./icons";

function Copy({ text, label }: { text: string; label: string }) {
  const [done, set] = useState(false);
  useEffect(() => {
    if (!done) return;
    const timer = setTimeout(() => set(false), 1500);
    return () => clearTimeout(timer);
  }, [done]);
  return (
    <IconButton
      icon={done ? IconCheck : IconCopy}
      label={done ? "Copied" : label}
      size={28}
      glyph={18}
      color={c.muted}
      on={() =>
        Clipboard.setStringAsync(text).then(
          () => {
            set(true);
            void Haptics.selectionAsync().catch(() => {});
          },
          () => {},
        )
      }
    />
  );
}

const heading = (fontSize: number, lineHeight: number) => ({
  fontFamily: font.bold,
  fontSize,
  lineHeight,
  marginTop: 14,
  marginBottom: 4,
});
const code = {
  fontFamily: font.mono,
  fontSize: 13,
  lineHeight: 20,
  color: c.foreground,
};
const styles = {
  body: { color: c.foreground, fontFamily: font.regular, ...type.body },
  paragraph: { marginTop: 0, marginBottom: 10 },
  heading1: heading(21, 28),
  heading2: heading(18, 25),
  heading3: heading(16, 23),
  heading4: heading(16, 23),
  heading5: heading(14, 19),
  heading6: heading(14, 19),
  strong: { fontFamily: font.bold, fontWeight: "normal" as const },
  link: { color: c.foreground, textDecorationLine: "underline" as const },
  hr: { backgroundColor: c.border, height: 1, marginVertical: 14 },
  blockquote: {
    backgroundColor: "transparent",
    borderColor: c.border,
    borderLeftWidth: 3,
    marginLeft: 0,
    paddingHorizontal: 12,
    marginBottom: 10,
  },
  bullet_list: { marginBottom: 6 },
  ordered_list: { marginBottom: 6 },
  bullet_list_icon: { marginLeft: 4, marginRight: 10, color: c.muted },
  ordered_list_icon: { marginLeft: 2, marginRight: 8, color: c.muted },
  code_inline: {
    ...code,
    fontSize: 14,
    backgroundColor: c.subtle,
    borderWidth: 0,
    padding: 0,
  },
  table: { borderColor: c.border, borderRadius: 8, marginBottom: 10 },
  tr: { borderColor: c.border },
  th: { padding: 8, fontFamily: font.bold },
  td: { padding: 8 },
};
function CodeBlock({ content, label }: { content: string; label: string }) {
  const text = content.replace(/\n$/, "");
  return (
    <View
      style={{
        width: "100%",
        borderRadius: 8,
        borderWidth: 1,
        borderColor: c.border,
        backgroundColor: c.card,
        overflow: "hidden",
        marginTop: 2,
        marginBottom: 12,
      }}
    >
      <View
        style={{
          minHeight: 32,
          paddingLeft: 12,
          paddingRight: 4,
          flexDirection: "row",
          alignItems: "center",
          justifyContent: "space-between",
          borderBottomWidth: 1,
          borderColor: c.border,
        }}
      >
        <Txt role="caption" weight="medium" color={c.muted}>
          {label}
        </Txt>
        <Copy text={text} label="Copy code" />
      </View>
      <ScrollView horizontal contentContainerStyle={{ padding: 12 }}>
        <Txt selectable style={code}>
          {text}
        </Txt>
      </ScrollView>
    </View>
  );
}
const rules: RenderRules = {
  fence: (node) => (
    <CodeBlock
      key={node.key}
      content={node.content}
      label={(node as unknown as { sourceInfo?: string }).sourceInfo || "text"}
    />
  ),
  code_block: (node) => (
    <CodeBlock key={node.key} content={node.content} label="text" />
  ),
};
export const Reply = memo(function Reply({
  text,
  live,
  parts,
  jump,
}: {
  parts?: Part[];
  jump?: (index: number) => void;
  text: string;
  live?: boolean;
}) {
  const tracks = parts?.filter((p) => p.kind === "track") ?? [];
  const content = parts?.some((p) => p.kind === "chart")
    ? text.replace(/`{3}vibe-chart[^]*?`{3}/g, "").trim()
    : text;
  const render: RenderRules = {
    ...rules,
    text: (node, _children, _parent, style, inherited) => {
      if (!tracks.length || !jump)
        return (
          <Text key={node.key} style={[inherited, style.text]}>
            {node.content}
          </Text>
        );
      const chunks: React.ReactNode[] = [];
      let start = 0;
      for (const match of node.content.matchAll(/@/g)) {
        const i = match.index!;
        if (i < start) continue;
        const track = tracks.find(
          (t) =>
            node.content.slice(i + 1, i + 1 + t.name.length).toLowerCase() ===
            t.name.toLowerCase(),
        );
        if (!track) continue;
        chunks.push(
          node.content.slice(start, i),
          <Text
            key={i}
            style={{ color: track.color, fontFamily: font.bold }}
            onPress={() => jump(track.track)}
          >
            @{track.name}
          </Text>,
        );
        start = i + 1 + track.name.length;
      }
      return (
        <Text key={node.key} style={[inherited, style.text]}>
          {chunks}
          {node.content.slice(start)}
        </Text>
      );
    },
  };
  return (
    <View style={{ paddingHorizontal: 4 }}>
      <Markdown style={styles} rules={render}>
        {content}
      </Markdown>
      {!live && (
        <View style={{ marginLeft: -7, marginTop: -6 }}>
          <Copy text={text} label="Copy reply" />
        </View>
      )}
    </View>
  );
});

const FOLDED = 176;
export const Question = memo(function Question({
  turn,
}: {
  turn: Pick<Turn, "question" | "attachments">;
}) {
  const [tall, set] = useState(false),
    [open, toggle] = useState(false);
  const folded = tall && !open;
  return (
    <View style={{ alignItems: "flex-end" }}>
      <View
        style={{
          maxWidth: "85%",
          borderRadius: 12,
          backgroundColor: c.bubble,
          paddingHorizontal: 13,
          paddingVertical: 9,
        }}
      >
        {turn.attachments?.map((name, i) => (
          <View
            key={i}
            style={{
              flexDirection: "row",
              gap: 6,
              alignItems: "center",
              marginBottom: 6,
              backgroundColor: c.screen + "55",
              padding: 7,
              borderRadius: 7,
            }}
          >
            <icons.Paperclip size={16} />
            <Txt selectable role="caption" style={{ flexShrink: 1 }}>
              {name}
            </Txt>
          </View>
        ))}
        <View style={folded && { maxHeight: FOLDED, overflow: "hidden" }}>
          <Txt
            selectable
            style={{ flexShrink: 0 }}
            onLayout={(e) =>
              // Fold only when opening at least doubles what is on screen.
              set(e.nativeEvent.layout.height >= FOLDED * 2)
            }
          >
            {turn.question}
          </Txt>
          {folded && (
            <View
              pointerEvents="none"
              style={{
                position: "absolute",
                left: 0,
                right: 0,
                bottom: 0,
                height: 28,
              }}
            >
              <Fade color={c.bubble} />
            </View>
          )}
        </View>
        {tall && (
          <Pressable
            accessibilityRole="button"
            accessibilityState={{ expanded: open }}
            onPress={() => toggle(!open)}
            style={{
              minHeight: 40,
              justifyContent: "center",
              alignItems: "flex-end",
            }}
          >
            <Txt role="label" weight="medium" color={c.muted}>
              {open ? "Show less" : "Show full message"}
            </Txt>
          </Pressable>
        )}
      </View>
      <View
        style={{
          flexDirection: "row",
          alignItems: "center",
          gap: 2,
          marginTop: 2,
        }}
      >
        <Copy text={turn.question} label="Copy message" />
      </View>
    </View>
  );
});

export function Fade({ color }: { color: string }) {
  const id = "fade" + React.useId().replace(/\W/g, "");
  return (
    <Svg width="100%" height="100%">
      <Defs>
        <LinearGradient id={id} x1="0" x2="0" y1="0" y2="1">
          <Stop offset={0} stopColor={color} stopOpacity={0} />
          <Stop offset={0.4} stopColor={color} stopOpacity={0.92} />
          <Stop offset={1} stopColor={color} stopOpacity={1} />
        </LinearGradient>
      </Defs>
      <Rect width="100%" height="100%" fill={`url(#${id})`} />
    </Svg>
  );
}

export function span(seconds: number) {
  const n = Math.max(0, Math.floor(seconds)),
    h = Math.floor(n / 3600),
    m = Math.floor(n / 60) % 60;
  return h ? `${h}h ${m}m` : m ? `${m}m ${n % 60}s` : `${n}s`;
}
function glyph(step: string): Icon {
  if (
    /^(measur|check|inspect|read|compar|listen|look|analy[sz]|review|search|view)/i.test(
      step,
    )
  )
    return icons.Search;
  if (
    /^(edit|add|chang|lower|rais|remov|mov|set|wrote|writ|adjust|creat|updat|cut)/i.test(
      step,
    )
  )
    return icons.Pencil;
  return icons.Settings;
}
function Step({ text, icon: Glyph }: { text: string; icon: Icon }) {
  return (
    <View style={{ flexDirection: "row", gap: 6 }}>
      <View
        style={{
          width: 24,
          height: 28,
          alignItems: "center",
          justifyContent: "center",
        }}
      >
        <Glyph size={18} color={c.muted} />
      </View>
      <Txt
        role="footnote"
        color={c.muted}
        style={{ flex: 1, paddingVertical: 4.5 }}
      >
        {text}
      </Txt>
    </View>
  );
}
const fold = {
  flexDirection: "row",
  alignItems: "center",
  gap: 8,
  minHeight: 44,
  paddingHorizontal: 4,
} as const;

export const Worked = memo(function Worked({ turn }: { turn: Turn }) {
  const [open, toggle] = useState(false);
  const reduced = useReducedMotion();
  const angle = useRef(new Animated.Value(0)).current;
  const count = turn.steps.length + turn.checks.length;
  const label =
    turn.workedSecs > 0 ? "Worked for " + span(turn.workedSecs) : "Worked";
  useEffect(() => {
    Animated.timing(angle, {
      toValue: open ? 1 : 0,
      duration: reduced ? 0 : 180,
      useNativeDriver: Platform.OS !== "web",
    }).start();
  }, [angle, open, reduced]);
  if (!turn.workedSecs && !count && !turn.origin) return null;
  return (
    <View>
      <Pressable
        accessibilityRole="button"
        accessibilityState={{ expanded: open }}
        disabled={!count}
        onPress={() => {
          void Haptics.selectionAsync().catch(() => {});
          toggle(!open);
        }}
        style={({ pressed }) => [fold, pressed && { opacity: 0.7 }]}
      >
        <Txt role="footnote" color={c.muted} style={tabular}>
          {turn.workedSecs || count ? label : "Producer"}
        </Txt>
        {!!turn.origin && (
          <Txt
            numberOfLines={1}
            role="caption"
            color={c.muted}
            style={{ flexShrink: 1 }}
          >
            · {turn.origin}
          </Txt>
        )}
        {!!count && (
          <Animated.View
            style={{
              transform: [
                {
                  rotate: angle.interpolate({
                    inputRange: [0, 1],
                    outputRange: ["0deg", "90deg"],
                  }),
                },
              ],
            }}
          >
            <IconChevronRight size={18} color={c.muted} />
          </Animated.View>
        )}
      </Pressable>
      {open && (
        <View style={{ paddingTop: 6 }}>
          {turn.steps.map((x, i) => (
            <Step key={"s" + i} text={x} icon={glyph(x)} />
          ))}
          {turn.checks.map((x, i) => (
            <Step key={"c" + i} text={x} icon={IconCheck} />
          ))}
        </View>
      )}
    </View>
  );
});

/** Producer stopped to ask. Tap an answer, or type another one below. */
export function Asks({
  question,
  answer,
}: {
  question: NonNullable<Thread["question"]>;
  answer: (text: string) => void;
}) {
  return (
    <View
      accessibilityRole="alert"
      style={{
        borderWidth: 1,
        borderColor: c.border,
        backgroundColor: c.card,
        borderRadius: 12,
        padding: 13,
        gap: 9,
      }}
    >
      <Txt weight="medium">{question.question}</Txt>
      {question.options.map((option) => (
        <Button key={option} full label={option} on={() => answer(option)} />
      ))}
    </View>
  );
}
function Plan({ steps }: { steps: NonNullable<Thread["plan"]> }) {
  return (
    <View
      style={{
        padding: 12,
        backgroundColor: c.card,
        borderRadius: 12,
        borderColor: c.border,
        borderWidth: 1,
      }}
    >
      <Txt role="caption" weight="bold" color={c.muted}>
        Plan · {steps.filter((x) => x.status === "done").length} of{" "}
        {steps.length}
      </Txt>
      {steps.map((x, i) => (
        <View
          key={i}
          style={{ flexDirection: "row", gap: 6 }}
          accessibilityLabel={x.step + ", " + x.status}
        >
          <View style={{ width: 24, height: 28, ...center }}>
            {x.status === "done" ? (
              <IconCheck size={18} color={c.muted} />
            ) : (
              <View
                style={{
                  width: 9,
                  height: 9,
                  borderRadius: 5,
                  borderWidth: 1.5,
                  borderColor: x.status === "doing" ? c.emerald : c.muted,
                  backgroundColor:
                    x.status === "doing" ? c.emerald : "transparent",
                }}
              />
            )}
          </View>
          <Txt
            role="footnote"
            color={x.status === "doing" ? c.foreground : c.muted}
            style={{ flex: 1, paddingVertical: 4.5 }}
          >
            {x.step}
          </Txt>
        </View>
      ))}
    </View>
  );
}
const center = { alignItems: "center", justifyContent: "center" } as const;

export function Working({ state }: { state: Thread }) {
  const [expanded, toggle] = useState(false);
  const [now, tick] = useState(Date.now());
  useEffect(() => {
    const timer = setInterval(() => tick(Date.now()), 1000);
    return () => clearInterval(timer);
  }, []);
  const steps = state.live?.steps ?? [],
    text = state.live?.text;
  const done = text ? steps : steps.slice(0, -1),
    current = steps.at(-1);
  return (
    <View style={{ gap: 10 }}>
      <View>
        <Pressable
          style={fold}
          disabled={!done.length}
          onPress={() => toggle(!expanded)}
          accessibilityRole="button"
          accessibilityState={{ expanded }}
        >
          <Txt role="footnote" color={c.muted} style={tabular}>
            {state.startedAt
              ? "Working for " + span((now - state.startedAt) / 1000)
              : "Working"}
          </Txt>
          {!!done.length && (
            <Txt role="caption" color={c.muted}>
              {done.length} {done.length === 1 ? "step" : "steps"}{" "}
              {expanded ? "▴" : "▾"}
            </Txt>
          )}
        </Pressable>
        {!!state.plan?.length && <Plan steps={state.plan} />}
        <View style={{ paddingTop: 6 }}>
          {expanded &&
            done.map((x, i) => <Step key={i} text={x} icon={glyph(x)} />)}
          {!text && !state.question && (
            <Shimmer
              key={current ?? "thinking"}
              label={current ?? "Thinking"}
              icon={current ? glyph(current) : IconBrain}
            />
          )}
        </View>
      </View>
      {!!text && <Reply live text={text} />}
    </View>
  );
}
