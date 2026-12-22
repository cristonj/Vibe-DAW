// Adapted from T3 Code mobile thread-work-log.tsx (ShimmeringWorkContent) and
// work-shimmer-steps.ts. T3 masks a gradient. Nested clip windows give the same
// soft sweep here without another native module.
import React, { useEffect, useRef, useState } from "react";
import { AccessibilityInfo, Animated, Platform, View } from "react-native";
import { Txt } from "./ui";
import { c } from "./theme";
import type { Icon } from "./icons";
const SWEEP = 1350,
  PAUSE = 1450,
  WIDTH = 72;
const BANDS = [
  { width: 72, opacity: 0.25 },
  { width: 44, opacity: 0.45 },
  { width: 20, opacity: 1 },
];
export function useReducedMotion() {
  const [reduced, set] = useState(false);
  useEffect(() => {
    let alive = true;
    AccessibilityInfo.isReduceMotionEnabled()
      .then((x) => alive && set(x))
      .catch(() => {});
    const sub = AccessibilityInfo.addEventListener("reduceMotionChanged", set);
    return () => {
      alive = false;
      sub?.remove();
    };
  }, []);
  return reduced;
}
export default function Shimmer({
  label,
  icon: Glyph,
}: {
  label: string;
  icon: Icon;
}) {
  const [width, measure] = useState(0);
  const reduced = useReducedMotion();
  const progress = useRef(new Animated.Value(0)).current;
  useEffect(() => {
    if (!width || reduced) return;
    progress.setValue(0);
    const loop = Animated.loop(
      Animated.sequence([
        Animated.timing(progress, {
          toValue: 1,
          duration: SWEEP,
          useNativeDriver: Platform.OS !== "web",
          isInteraction: false,
        }),
        Animated.delay(PAUSE),
      ]),
    );
    loop.start();
    return () => loop.stop();
  }, [progress, reduced, width]);
  const content = (color: string) => (
    <View style={{ flexDirection: "row", alignItems: "center", gap: 6 }}>
      <View
        style={{
          width: 24,
          height: 28,
          alignItems: "center",
          justifyContent: "center",
        }}
      >
        <Glyph size={19} color={color} />
      </View>
      <Txt
        role="footnote"
        color={color}
        numberOfLines={1}
        style={{ flexShrink: 1 }}
      >
        {label}
      </Txt>
    </View>
  );
  return (
    <View
      accessible
      accessibilityLabel={label}
      style={{ alignSelf: "flex-start", maxWidth: "100%", overflow: "hidden" }}
      onLayout={(e) => measure(e.nativeEvent.layout.width)}
    >
      {content(c.muted)}
      {!!width &&
        !reduced &&
        BANDS.map((band) => {
          const inset = (WIDTH - band.width) / 2;
          const x = (sign: number) =>
            progress.interpolate({
              inputRange: [0, 1],
              outputRange: [sign * (inset - WIDTH), sign * (inset + width)],
            });
          return (
            <Animated.View
              key={band.width}
              pointerEvents="none"
              accessibilityElementsHidden
              importantForAccessibility="no-hide-descendants"
              style={{
                position: "absolute",
                top: 0,
                bottom: 0,
                left: 0,
                width: band.width,
                overflow: "hidden",
                opacity: band.opacity,
                transform: [{ translateX: x(1) }],
              }}
            >
              <Animated.View
                style={{ width, transform: [{ translateX: x(-1) }] }}
              >
                {content(c.foreground)}
              </Animated.View>
            </Animated.View>
          );
        })}
    </View>
  );
}
