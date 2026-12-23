import { Key, feel, Bevel } from "./Hardware";
// Shared controls. Adapted from T3 Code mobile components/ui: AppText, Button,
// IconButton, ControlPill, GlassSurface, GlassBackdrop, EmptyState, Notice,
// ListSection, ListRowLayout, Menu and Sheet. See THIRD_PARTY.md.
import React, { useEffect, useRef, useState, type ReactNode } from "react";
import {
  ActivityIndicator,
  Animated,
  Dimensions,
  Keyboard,
  Modal,
  PanResponder,
  Platform,
  Pressable,
  StyleSheet,
  Text,
  TextInput,
  View,
  useWindowDimensions,
  type StyleProp,
  type TextProps,
  type TextStyle,
  type ViewStyle,
} from "react-native";
import { BlurView } from "expo-blur";
import {
  GlassView,
  isLiquidGlassAvailable,
  isGlassEffectAPIAvailable,
} from "expo-glass-effect";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import type { NativeStackScreenProps } from "@react-navigation/native-stack";
import { dismisses, friendly, type Item } from "./state";
import { c, font, type } from "./theme";
import { IconCheck, type Icon } from "./icons";
export type Routes = {
  Songs: undefined;
  Song: Item & { focusTrack?: number };
  Thread: {
    id: string;
    thread: string | null;
    title: string;
    song?: string;
    draft?: string;
    item: Item;
    duration: number;
  };
};
export type Screen<K extends keyof Routes> = NativeStackScreenProps<Routes, K>;
export const s = StyleSheet.create({
  page: { padding: 20, gap: 16, paddingBottom: 56 },
  fill: { flex: 1 },
  row: { flexDirection: "row", alignItems: "center", gap: 12 },
  card: {
    backgroundColor: c.card,
    borderRadius: 24,
    padding: 16,
    gap: 12,
    borderWidth: 1,
    borderColor: c.border,
  },
  pill: {
    minWidth: 44,
    minHeight: 44,
    paddingHorizontal: 20,
    alignItems: "center",
    justifyContent: "center",
    flexDirection: "row",
    gap: 8,
    borderRadius: 24,
    backgroundColor: c.subtle,
  },
  error: { color: c.onDanger, fontFamily: font.regular, ...type.footnote },
});
/** An error as a sentence, without JavaScript's "Error: " prefix. */
export const explain = (e: unknown) =>
  friendly(e instanceof Error ? e.message : String(e));

export function Txt({
  role = "body",
  weight = "regular",
  color = c.foreground,
  style,
  ...props
}: Omit<TextProps, "role"> & {
  role?: keyof typeof type;
  weight?: "regular" | "medium" | "bold";
  color?: string;
  style?: StyleProp<TextStyle>;
}) {
  return (
    <Text
      {...props}
      style={[{ fontFamily: font[weight], color }, type[role], style]}
    />
  );
}

export function Button({
  label,
  on,
  light = false,
  selected,
  danger = false,
  disabled = false,
  loading = false,
  full = false,
  compact = false,
  hint,
  icon: Glyph,
}: {
  label: string;
  on: () => void;
  light?: boolean;
  selected?: boolean;
  danger?: boolean;
  disabled?: boolean;
  loading?: boolean;
  full?: boolean;
  compact?: boolean;
  hint?: string;
  icon?: Icon;
}) {
  const color = danger
    ? c.onDanger
    : selected === false
      ? c.muted
      : c.foreground;
  return (
    <View style={{ alignSelf: full ? "stretch" : "flex-start" }}>
      <Key
        label={hint ?? label}
        on={on}
        active={selected}
        emphasis={light && !danger && !selected}
        disabled={disabled || loading}
        tone={danger ? c.danger : undefined}
        style={{
          minHeight: compact ? 33 : 44,
          paddingHorizontal: compact ? 12 : 18,
        }}
      >
        {loading ? (
          <ActivityIndicator size="small" color={color} />
        ) : (
          Glyph && (
            <View pointerEvents="none">
              <Glyph size={compact ? 18 : 21} color={color} />
            </View>
          )
        )}
        <Txt
          role={compact ? "label" : "footnote"}
          weight="bold"
          color={color}
          numberOfLines={1}
        >
          {label}
        </Txt>
      </Key>
    </View>
  );
}

export function IconButton({
  icon: Glyph,
  label,
  on,
  size = 44,
  glyph = 24,
  color = c.foreground,
  style,
  disabled,
}: {
  icon: Icon;
  label: string;
  on: () => void;
  size?: number;
  glyph?: number;
  color?: string;
  style?: StyleProp<ViewStyle>;
  disabled?: boolean;
}) {
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={label}
      disabled={disabled}
      onPress={() => {
        feel();
        on();
      }}
      hitSlop={Math.max(0, (44 - size) / 2)}
      style={({ pressed }) => [
        {
          width: size,
          height: size,
          borderRadius: size / 2,
          alignItems: "center",
          justifyContent: "center",
          opacity: disabled ? 0.45 : pressed ? 0.7 : 1,
        },
        style,
      ]}
    >
      {!!style && <Bevel />}
      <Glyph size={glyph} color={color} />
    </Pressable>
  );
}

/** Liquid Glass where iOS has it, otherwise blur under a dark tint. */
export function Glass({
  children,
  style,
}: {
  children?: ReactNode;
  style?: StyleProp<ViewStyle>;
}) {
  if (
    Platform.OS === "ios" &&
    isGlassEffectAPIAvailable() &&
    isLiquidGlassAvailable()
  )
    return (
      <GlassView
        glassEffectStyle="regular"
        tintColor="#24294444"
        colorScheme="dark"
        style={style}
      >
        {children}
      </GlassView>
    );
  return (
    <View
      style={[
        { overflow: "hidden", borderWidth: 1, borderColor: c.composerBorder },
        style,
      ]}
    >
      <BlurView
        pointerEvents="none"
        intensity={80}
        tint="dark"
        style={StyleSheet.absoluteFill}
      />
      <View
        pointerEvents="none"
        style={[StyleSheet.absoluteFill, { backgroundColor: c.glass }]}
      />
      {children}
    </View>
  );
}

export function EmptyState({
  title,
  detail,
  children,
}: {
  title: string;
  detail: string;
  children?: ReactNode;
}) {
  return (
    <View
      style={{
        alignItems: "center",
        paddingHorizontal: 28,
        paddingVertical: 28,
      }}
    >
      <Txt role="headline" weight="bold" style={{ textAlign: "center" }}>
        {title}
      </Txt>
      <Txt
        role="footnote"
        color={c.muted}
        style={{ textAlign: "center", marginTop: 8, maxWidth: 300 }}
      >
        {detail}
      </Txt>
      {children && <View style={{ marginTop: 18 }}>{children}</View>}
    </View>
  );
}

export function Notice({ message }: { message: string }) {
  return (
    <View
      accessibilityRole="alert"
      style={{
        backgroundColor: c.danger,
        borderRadius: 16,
        paddingHorizontal: 14,
        paddingVertical: 10,
      }}
    >
      <Txt role="footnote" color={c.onDanger}>
        {message}
      </Txt>
    </View>
  );
}

/** A quiet label with a hairline running to the edge, as above T3's thread groups. */
export function Section({
  title,
  children,
}: {
  title: string;
  children?: ReactNode;
}) {
  return (
    <View
      style={{
        flexDirection: "row",
        alignItems: "center",
        gap: 10,
        paddingHorizontal: 20,
        minHeight: 34,
      }}
    >
      <Txt
        accessibilityRole="header"
        role="label"
        weight="medium"
        color={c.muted}
      >
        {title}
      </Txt>
      <View style={{ height: 1, flex: 1, backgroundColor: c.border }} />
      {children}
    </View>
  );
}

export function Row({
  children,
  on,
  label,
  last,
  inset = 20,
}: {
  children: ReactNode;
  on: () => void;
  label?: string;
  last?: boolean;
  inset?: number;
}) {
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={label}
      onPress={on}
      style={({ pressed }) => pressed && { backgroundColor: c.rowHover }}
    >
      <View style={{ paddingHorizontal: 20, paddingVertical: 10 }}>
        {children}
      </View>
      {!last && (
        <View
          style={{ marginLeft: inset, height: 1, backgroundColor: c.border }}
        />
      )}
    </Pressable>
  );
}

export type Action = {
  id: string;
  title: string;
  detail?: string;
  icon: Icon;
  selected?: boolean;
  danger?: boolean;
  on: () => void;
};
const MENU_WIDTH = 256;
/** A popover menu that opens beside its trigger. */
export function Menu({
  actions,
  children,
}: {
  actions: Action[];
  children: (open: () => void) => ReactNode;
}) {
  const anchor = useRef<React.ComponentRef<typeof View>>(null);
  const [at, place] = useState<{
    x: number;
    y: number;
    w: number;
    h: number;
  }>();
  const window = useWindowDimensions();
  const close = () => place(undefined);
  const above = !!at && at.y > window.height / 2;
  return (
    <View ref={anchor} collapsable={false}>
      {children(() =>
        anchor.current?.measureInWindow((x, y, w, h) => place({ x, y, w, h })),
      )}
      <Modal
        visible={!!at}
        transparent
        animationType="fade"
        onRequestClose={close}
      >
        <Pressable
          accessibilityLabel="Close menu"
          style={StyleSheet.absoluteFill}
          onPress={close}
        />
        {at && (
          <Glass
            style={{
              position: "absolute",
              width: MENU_WIDTH,
              borderRadius: 24,
              paddingVertical: 6,
              left: Math.max(
                12,
                Math.min(
                  at.x + at.w - MENU_WIDTH,
                  window.width - MENU_WIDTH - 12,
                ),
              ),
              ...(above
                ? { bottom: window.height - at.y + 12 }
                : { top: at.y + at.h + 6 }),
            }}
          >
            {actions.map((a) => {
              const color = a.danger ? c.onDanger : c.foreground;
              return (
                <Pressable
                  key={a.id}
                  accessibilityRole="menuitem"
                  accessibilityState={{ selected: a.selected }}
                  onPress={() => {
                    close();
                    a.on();
                  }}
                  style={({ pressed }) => [
                    {
                      minHeight: 48,
                      flexDirection: "row",
                      alignItems: "center",
                      gap: 12,
                      paddingHorizontal: 16,
                      paddingVertical: 8,
                    },
                    pressed && { backgroundColor: c.borderSubtle },
                  ]}
                >
                  <a.icon size={22} color={color} />
                  <View style={s.fill}>
                    <Txt color={color}>{a.title}</Txt>
                    {a.detail && (
                      <Txt role="label" color={c.muted}>
                        {a.detail}
                      </Txt>
                    )}
                  </View>
                  {a.selected && <IconCheck size={17} color={color} />}
                </Pressable>
              );
            })}
          </Glass>
        )}
      </Modal>
    </View>
  );
}

/** How far below its top edge a sheet can be grabbed. */
const SHEET_GRIP = 84;
/** Room the keyboard takes at the bottom of the screen while `on`. */
function useKeyboard(on: boolean) {
  const [height, set] = useState(0);
  useEffect(() => {
    if (!on || Platform.OS !== "ios") return;
    // A field in the screen behind may have opened it already.
    set(Keyboard.metrics()?.height ?? 0);
    const change = Keyboard.addListener("keyboardWillChangeFrame", (e) => {
      Keyboard.scheduleLayoutAnimation(e);
      const { screenY, height } = e.endCoordinates;
      // A hidden or undocked keyboard reports a frame below or above the edge.
      const covered = Dimensions.get("screen").height - screenY;
      set(covered > height + 1 ? 0 : Math.max(0, covered));
    });
    const hide = Keyboard.addListener("keyboardWillHide", (e) => {
      Keyboard.scheduleLayoutAnimation(e);
      set(0);
    });
    return () => {
      change.remove();
      hide.remove();
      set(0);
    };
  }, [on]);
  return height;
}
export function Sheet({
  open,
  close,
  locked = false,
  children,
}: {
  open: boolean;
  locked?: boolean;
  close: () => void;
  children: ReactNode;
}) {
  const insets = useSafeAreaInsets();
  const window = useWindowDimensions();
  const [y] = useState(() => new Animated.Value(0));
  const height = useRef(0);
  const keyboard = useKeyboard(open);
  const floor = window.height - keyboard;
  const live = useRef({ close, floor, locked });
  live.current = { close, floor, locked };
  useEffect(() => {
    if (open) y.setValue(0);
  }, [open, y]);
  const [pan] = useState(() => {
    const native = Platform.OS !== "web";
    const settle = () =>
      Animated.spring(y, {
        toValue: 0,
        bounciness: 0,
        useNativeDriver: native,
      }).start();
    return PanResponder.create({
      // Only the handle and title drag, so lists inside keep scrolling.
      onMoveShouldSetPanResponderCapture: (_, g) =>
        !live.current.locked &&
        g.dy > 5 &&
        g.dy > Math.abs(g.dx) &&
        g.y0 < live.current.floor - height.current + SHEET_GRIP,
      onPanResponderMove: (_, g) => y.setValue(Math.max(0, g.dy)),
      onPanResponderTerminationRequest: () => false,
      onPanResponderTerminate: settle,
      onPanResponderRelease: (_, g) => {
        if (live.current.locked || !dismisses(g.dy, g.vy, height.current))
          return settle();
        feel("pick");
        Animated.timing(y, {
          toValue: height.current,
          duration: 180,
          useNativeDriver: native,
        }).start(() => live.current.close());
      },
    });
  });
  return (
    <Modal
      visible={open}
      transparent
      animationType="slide"
      onRequestClose={locked ? undefined : close}
    >
      <Pressable
        disabled={locked}
        accessibilityLabel="Close"
        style={[s.fill, { backgroundColor: c.backdrop }]}
        onPress={close}
      />
      {/* The dim layer stays put while the sheet follows the finger. */}
      <View style={{ backgroundColor: c.backdrop, paddingBottom: keyboard }}>
        <Animated.View
          {...pan.panHandlers}
          onLayout={(e) => (height.current = e.nativeEvent.layout.height)}
          style={{ transform: [{ translateY: y }] }}
        >
          <Glass
            style={{
              maxHeight: Math.max(0, floor - insets.top - 8),
              overflow: "hidden",
              borderTopLeftRadius: 32,
              borderTopRightRadius: 32,
              borderWidth: 1,
              borderBottomWidth: 0,
              borderColor: c.border,
              padding: 24,
              paddingTop: 12,
              paddingBottom: keyboard ? 16 : Math.max(24, insets.bottom + 8),
            }}
          >
            <View
              style={{
                alignSelf: "center",
                width: 36,
                height: 5,
                borderRadius: 3,
                backgroundColor: "#3a3a3a",
                marginBottom: 20,
              }}
            />
            {children}
          </Glass>
        </Animated.View>
      </View>
    </Modal>
  );
}

export function Search({
  value,
  change,
  label,
  children,
}: {
  value: string;
  change: (v: string) => void;
  label: string;
  children?: React.ReactNode;
}) {
  const [focused, focus] = useState(false);
  return (
    <View style={[s.row, { marginHorizontal: 16, marginVertical: 8 }]}>
      <View
        style={[
          s.row,
          {
            flex: 1,
            borderRadius: 12,
            backgroundColor: c.card,
            paddingLeft: 12,
            borderWidth: 1,
            borderColor: focused ? c.muted : c.card,
          },
        ]}
      >
        <TextInput
          onFocus={() => focus(true)}
          onBlur={() => focus(false)}
          accessibilityLabel={label}
          placeholder={label}
          value={value}
          placeholderTextColor={c.muted}
          onChangeText={change}
          autoCorrect={false}
          returnKeyType="search"
          keyboardAppearance="dark"
          style={[
            {
              flex: 1,
              minWidth: 0,
              minHeight: 44,
              color: c.foreground,
              fontFamily: font.regular,
              fontSize: 16,
            },
            Platform.OS === "web" && ({ outlineStyle: "none" } as object),
          ]}
        />
        {!!value && (
          <Pressable
            accessibilityRole="button"
            accessibilityLabel="Clear search"
            onPress={() => change("")}
            style={{
              minWidth: 44,
              minHeight: 44,
              alignItems: "center",
              justifyContent: "center",
            }}
          >
            <Txt role="title" color={c.muted}>
              ×
            </Txt>
          </Pressable>
        )}
      </View>
      {children}
    </View>
  );
}
