// Adapted from T3 Code mobile ComposerSurface.tsx, ComposerToolbar.tsx,
// ComposerModelControl.tsx, ThreadComposer.tsx, ThreadQueueControl.tsx and
// floating-working-control.tsx. See THIRD_PARTY.md.
import React, { useState } from "react";
import { Platform, Pressable, ScrollView, TextInput, View } from "react-native";
import { BrandFill } from "./Brand";
import { Glass, IconButton, Sheet, Txt } from "./ui";
import { c, font, type } from "./theme";
import {
  IconArrowUp,
  IconChevronDown,
  icons,
  IconStop,
  type Icon,
} from "./icons";

/** A 30pt disc inside a 44pt target. */
function Action({
  icon: Glyph,
  label,
  on,
  disabled,
  danger,
}: {
  icon: Icon;
  label: string;
  on: () => void;
  disabled?: boolean;
  danger?: boolean;
}) {
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={label}
      accessibilityState={{ disabled }}
      disabled={disabled}
      onPress={on}
      style={({ pressed }) => ({
        width: 44,
        height: 44,
        alignItems: "center",
        justifyContent: "center",
        opacity: pressed ? 0.7 : 1,
      })}
    >
      <View
        style={{
          width: 30,
          height: 30,
          borderRadius: 15,
          overflow: "hidden",
          alignItems: "center",
          justifyContent: "center",
          backgroundColor: danger
            ? c.foreground
            : disabled
              ? c.disabled
              : c.primary,
        }}
      >
        {!danger && !disabled && <BrandFill />}
        <Glyph
          size={danger ? 20 : 23}
          color={disabled && !danger ? c.muted : c.onPrimary}
        />
      </View>
    </Pressable>
  );
}

export default function Composer({
  draft,
  change,
  busy,
  asked,
  mic,
  attached,
  sending,
  send,
  stop,
}: {
  draft: string;
  change: (text: string) => void;
  busy: boolean;
  /** Producer waits for an answer. */
  asked?: boolean;
  mic?: React.ReactNode;
  attached?: boolean;
  sending: boolean;
  send: () => void;
  stop: () => void;
}) {
  // A hidden copy of the draft at the one-row width decides when to expand, so
  // the wider expanded editor can't cause a collapse loop.
  const [width, measure] = useState(0),
    [tools, reserve] = useState(0),
    [lines, count] = useState(1);
  const expanded = !!draft && lines > 1;
  const empty = !draft.trim() && !attached;
  return (
    <Glass style={{ borderRadius: 16 }}>
      {width > 0 && tools > 0 && (
        <View
          pointerEvents="none"
          accessibilityElementsHidden
          importantForAccessibility="no-hide-descendants"
          style={{
            position: "absolute",
            opacity: 0,
            width: width - tools - 28,
          }}
        >
          <Txt
            aria-hidden
            onLayout={(e) =>
              count(
                Math.round(e.nativeEvent.layout.height / type.body.lineHeight),
              )
            }
          >
            {draft.endsWith("\n") ? draft + " " : draft || " "}
          </Txt>
        </View>
      )}
      <View
        onLayout={(e) => measure(e.nativeEvent.layout.width)}
        style={{
          flexDirection: expanded ? "column" : "row",
          alignItems: expanded ? "stretch" : "flex-end",
          paddingVertical: 4,
          paddingRight: 4,
        }}
      >
        <TextInput
          accessibilityLabel="Message Producer"
          multiline
          {...(Platform.OS === "web" && {
            rows: expanded ? Math.min(lines, 5) : 1,
          })}
          editable={!sending}
          value={draft}
          onChangeText={change}
          placeholder={
            asked
              ? "Type another answer"
              : busy
                ? "Queue a follow-up"
                : "Message Producer"
          }
          placeholderTextColor={c.muted}
          selectionColor={c.foreground}
          keyboardAppearance="dark"
          style={[
            {
              fontFamily: font.regular,
              fontSize: type.body.fontSize,
              lineHeight: type.body.lineHeight,
              color: c.foreground,
              paddingLeft: 16,
              paddingRight: expanded ? 12 : 4,
              paddingTop: 10,
              paddingBottom: 11,
              minHeight: 44,
              maxHeight: type.body.lineHeight * 5 + 21,
            },
            !expanded && { flex: 1 },
            Platform.OS === "web" && ({ outlineStyle: "none" } as object),
          ]}
        />
        <View
          onLayout={(e) => reserve(e.nativeEvent.layout.width)}
          style={{
            flexDirection: "row",
            alignItems: "center",
            alignSelf: "flex-end",
          }}
        >
          {mic}
          {busy && (
            <Action
              danger
              icon={IconStop}
              label="Stop Producer"
              disabled={sending}
              on={stop}
            />
          )}
          {(!busy || !empty) && (
            <Action
              icon={IconArrowUp}
              label={busy ? "Queue follow-up" : "Send"}
              disabled={empty || sending}
              on={send}
            />
          )}
        </View>
      </View>
    </Glass>
  );
}

/** The floating row above the composer: connection, queue and scroll to end. */
export function Floating({
  offline,
  queue,
  away,
  scroll,
}: {
  offline: string;
  queue: string[];
  away: boolean;
  scroll: () => void;
}) {
  const [open, show] = useState(false);
  if (!offline && !queue.length && !away) return null;
  return (
    <View
      pointerEvents="box-none"
      style={{
        flexDirection: "row",
        justifyContent: "center",
        alignItems: "center",
        gap: 16,
        marginBottom: 8,
      }}
    >
      {(!!offline || !!queue.length) && (
        <Glass style={{ borderRadius: 22, flexShrink: 1 }}>
          <View
            style={{
              flexDirection: "row",
              alignItems: "center",
              minHeight: 42,
            }}
          >
            {!!offline && (
              <View
                accessibilityRole="alert"
                style={{
                  flexDirection: "row",
                  alignItems: "center",
                  gap: 8,
                  paddingHorizontal: 16,
                  flexShrink: 1,
                }}
              >
                <View
                  style={{
                    width: 8,
                    height: 8,
                    borderRadius: 4,
                    backgroundColor: "#fb2c36",
                  }}
                />
                <Txt
                  role="label"
                  weight="medium"
                  numberOfLines={2}
                  style={{ flexShrink: 1 }}
                >
                  {offline}
                </Txt>
              </View>
            )}
            {!!queue.length && (
              <Pressable
                accessibilityRole="button"
                accessibilityLabel={`Show ${queue.length} queued`}
                onPress={() => show(true)}
                style={({ pressed }) => ({
                  flexDirection: "row",
                  alignItems: "center",
                  gap: 8,
                  height: 42,
                  paddingHorizontal: 16,
                  opacity: pressed ? 0.7 : 1,
                })}
              >
                <icons.Layers size={19} color={c.foreground} />
                <Txt role="label" weight="medium">
                  {queue.length} queued
                </Txt>
              </Pressable>
            )}
          </View>
        </Glass>
      )}
      {away && (
        <Glass style={{ borderRadius: 22 }}>
          <IconButton
            icon={IconChevronDown}
            label="Scroll to end"
            size={42}
            on={scroll}
          />
        </Glass>
      )}
      <Sheet open={open} close={() => show(false)}>
        <Txt role="title" weight="bold">
          Queued
        </Txt>
        <Txt role="footnote" color={c.muted} style={{ marginTop: 4 }}>
          Producer starts these in order when it is free.
        </Txt>
        <ScrollView style={{ maxHeight: 320, marginTop: 12 }}>
          {queue.map((text, i) => (
            <View
              key={i}
              style={{
                flexDirection: "row",
                gap: 12,
                paddingVertical: 14,
                borderTopWidth: i ? 1 : 0,
                borderColor: c.border,
              }}
            >
              <Txt role="footnote" color={c.muted}>
                {i + 1}
              </Txt>
              <Txt role="footnote" style={{ flex: 1 }} numberOfLines={3}>
                {text}
              </Txt>
            </View>
          ))}
          {!queue.length && (
            <Txt role="footnote" color={c.muted}>
              Nothing is queued.
            </Txt>
          )}
        </ScrollView>
      </Sheet>
    </View>
  );
}
