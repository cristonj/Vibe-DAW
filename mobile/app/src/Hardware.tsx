import React, {
  useEffect,
  useId,
  useRef,
  useState,
  type ReactNode,
} from "react";
import {
  AccessibilityInfo,
  Animated,
  Easing,
  Platform,
  Pressable,
  StyleSheet,
  Text,
  View,
  type TextStyle,
  type ViewStyle,
  type StyleProp,
} from "react-native";
const MaskedView = require("@react-native-masked-view/masked-view")
  .default as React.ComponentType<{
  style: StyleProp<ViewStyle>;
  maskElement: React.ReactElement;
  children: ReactNode;
}>;
import Svg, { Defs, LinearGradient, Stop, Rect } from "react-native-svg";
import * as Haptics from "expo-haptics";
import { c } from "./theme";

export function feel(kind: "tap" | "pick" | "success" | "error" = "tap") {
  if (Platform.OS === "web") return;
  const h =
    kind === "tap"
      ? Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Light)
      : kind === "pick"
        ? Haptics.selectionAsync()
        : Haptics.notificationAsync(
            kind === "success"
              ? Haptics.NotificationFeedbackType.Success
              : Haptics.NotificationFeedbackType.Error,
          );
  void h.catch(() => {});
}
const palettes = [
  ["#a567ff", "#ff3d93", "#ffa119"],
  ["#748fff", "#44e1fa", "#00f09c"],
  ["#f8f8f8", "#f8f8f8", "#f8f8f8"],
];
function idOf(id: string) {
  return "cap" + id.replace(/[^a-zA-Z0-9]/g, "");
}
// Like desktop gradient_surface, sample the ramp at abs(x - drift).
export function Drift({
  palette = 0,
  motion = true,
}: {
  palette?: number;
  motion?: boolean;
}) {
  const id = idOf(useId());
  const phase = useRef(new Animated.Value(0.5)).current;
  const [width, measure] = useState(0);
  const [reduce, limit] = useState(false);
  const translateX = React.useMemo(
    () => Animated.multiply(phase, -width),
    [phase, width],
  );
  useEffect(() => {
    void AccessibilityInfo.isReduceMotionEnabled()
      .then(limit)
      .catch(() => {});
    const sub = AccessibilityInfo.addEventListener(
      "reduceMotionChanged",
      limit,
    );
    return () => sub.remove();
  }, []);
  useEffect(() => {
    if (!motion || reduce) {
      phase.setValue(1);
      return;
    }
    const move = (toValue: number, duration: number) =>
      Animated.timing(phase, {
        toValue,
        duration,
        easing: Easing.inOut(Easing.sin),
        useNativeDriver: Platform.OS !== "web",
        isInteraction: false,
      });
    const loop = Animated.loop(
      Animated.sequence([move(1, 5500), move(0, 11000), move(0.5, 5500)]),
    );
    loop.start();
    return () => loop.stop();
  }, [phase, motion, reduce]);
  const [a, b, d] = palettes[palette] ?? palettes[0];
  return (
    <View
      pointerEvents="none"
      style={[StyleSheet.absoluteFill, { overflow: "hidden" }]}
      onLayout={(e) => measure(e.nativeEvent.layout.width)}
    >
      <Animated.View
        style={{
          height: "100%",
          width: "200%",
          transform: [{ translateX }],
        }}
      >
        <Svg width="100%" height="100%">
          <Defs>
            <LinearGradient id={id} x1="0%" x2="100%" y1="0%" y2="0%">
              {[d, b, a, b, d].map((color, i) => (
                <Stop key={i} offset={i / 4} stopColor={color} />
              ))}
            </LinearGradient>
          </Defs>
          <Rect width="100%" height="100%" fill={"url(#" + id + ")"} />
        </Svg>
      </Animated.View>
    </View>
  );
}
export function Ink({
  text,
  style,
  stops,
}: {
  text: string;
  style: TextStyle;
  stops: { color: string; offset: number }[];
}) {
  const id = idOf(useId());
  if (Platform.OS === "web") {
    const ramp = stops
      .map((s) => s.color + " " + s.offset * 100 + "%")
      .join(",");
    return (
      <Text
        style={[
          style,
          {
            backgroundImage: "linear-gradient(90deg," + ramp + ")",
            backgroundClip: "text",
            color: "transparent",
          } as TextStyle,
        ]}
      >
        {text}
      </Text>
    );
  }
  // Keep the shadow outside the alpha mask. Masking the glow blurs the letters.
  const { opacity, textShadowColor, textShadowRadius, ...face } = style;
  return (
    <View style={{ opacity }}>
      <Text
        style={[
          face,
          { color: "transparent", textShadowColor, textShadowRadius },
        ]}
      >
        {text}
      </Text>
      <MaskedView
        style={StyleSheet.absoluteFill}
        maskElement={<Text style={[face, { color: "white" }]}>{text}</Text>}
      >
        <Svg width="100%" height="100%">
          <Defs>
            <LinearGradient id={id} x1="0%" y1="0%" x2="100%" y2="0%">
              {stops.map((stop, i) => (
                <Stop key={i} offset={stop.offset} stopColor={stop.color} />
              ))}
            </LinearGradient>
          </Defs>
          <Rect width="100%" height="100%" fill={"url(#" + id + ")"} />
        </Svg>
      </MaskedView>
    </View>
  );
}
/** The desktop key's lower edge. Uneven borders draw as a clipped strip on iOS. */
export const edge = "0 2px 0 #0a0a0a";
export function Bevel() {
  const id = idOf(useId());
  // Native layout sizes an absolute child's percentages without the parent's
  // padding, so the wrapper fills the key and the drawing fills the wrapper.
  return (
    <View pointerEvents="none" style={StyleSheet.absoluteFill}>
      <Svg width="100%" height="100%">
        <Defs>
          <LinearGradient id={id} x1="0%" x2="0%" y1="0%" y2="100%">
            <Stop offset="0" stopColor="#ffffff" stopOpacity={0.28} />
            <Stop offset=".09" stopColor="#ffffff" stopOpacity={0.095} />
            <Stop offset=".52" stopColor="#ffffff" stopOpacity={0.025} />
            <Stop offset=".9" stopColor="#000000" stopOpacity={0.11} />
            <Stop offset="1" stopColor="#000000" stopOpacity={0.29} />
          </LinearGradient>
        </Defs>
        <Rect width="100%" height="100%" rx={7} fill={"url(#" + id + ")"} />
      </Svg>
    </View>
  );
}
export function Key({
  label,
  on,
  children,
  style,
  active,
  emphasis,
  brand,
  disabled,
  tone,
}: {
  label: string;
  on: () => void;
  children: ReactNode;
  style?: StyleProp<ViewStyle>;
  active?: boolean;
  emphasis?: boolean;
  brand?: boolean;
  disabled?: boolean;
  tone?: string;
}) {
  const accented = !tone && !brand && (active || emphasis);
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={label}
      disabled={disabled}
      accessibilityState={{ disabled, selected: active }}
      hitSlop={{ left: 2, right: 2, top: 5, bottom: 5 }}
      onPress={() => {
        feel(active === undefined ? "tap" : "pick");
        on();
      }}
      style={{
        borderRadius: 8,
        opacity: disabled ? 0.46 : 1,
        backgroundColor: brand ? "#642e53" : "#0c0c0c",
        paddingBottom: 2,
        boxShadow: brand ? "0 1px 7px #ad67ff48" : "0 2px 4px #00000060",
      }}
    >
      {({ pressed }) => (
        <View
          style={[
            {
              alignItems: "center",
              justifyContent: "center",
              flexDirection: "row",
              paddingHorizontal: 10,
              gap: 6,
              minHeight: 34,
            },
            style,
            {
              overflow: "hidden",
              backgroundColor:
                tone ??
                (active ? c.selected : emphasis ? c.emphasis : c.subtle),
              borderWidth: brand || tone ? 0 : 1,
              borderColor: accented
                ? c.selectedBorder
                : pressed
                  ? c.border
                  : c.borderSubtle,
              borderRadius: 7,
              transform: [{ translateY: pressed ? 1.5 : active ? 0.5 : 0 }],
            },
          ]}
        >
          {brand && <Drift />}
          <Bevel />
          {children}
        </View>
      )}
    </Pressable>
  );
}
