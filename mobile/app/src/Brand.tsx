import { Drift, Bevel } from "./Hardware";
import React from "react";
import { Image, View } from "react-native";

import { c } from "./theme";

import { Animated, Easing, Platform, Pressable } from "react-native";
import { useReducedMotion } from "./Shimmer";
import type { Signal } from "./Signal";
// Letter regions and keyframes from src/skin/wordmark.rs.
const bop = [
    [0.0, 0.0, 1.0, 1.0],
    [0.32, -0.1, 0.97, 1.04],
    [0.56, 0.015, 1.04, 0.96],
    [0.74, -0.025, 0.995, 1.01],
    [0.88, 0.004, 1.0, 1.0],
    [1.0, 0.0, 1.0, 1.0],
  ],
  drop = [
    [0.0, -2.6, 1.0, 1.0],
    [0.38, 0.0, 1.14, 0.84],
    [0.52, -0.62, 0.96, 1.05],
    [0.66, 0.0, 1.07, 0.93],
    [0.78, -0.18, 1.0, 1.0],
    [0.88, 0.0, 1.02, 0.98],
    [1.0, 0.0, 1.0, 1.0],
  ];
const regions = [
  [0, 0, 91, 107],
  [91, 28, 119.3, 107],
  [119.3, 0, 197.9, 107],
  [197.9, 0, 274.4, 107],
  [91, 0, 119.3, 28],
];
const mark = require("../assets/wordmark.png");
const native = Platform.OS !== "web";
function curve(progress: Animated.Value, keys: number[][], column: number) {
  const inputRange: number[] = [],
    outputRange: number[] = [];
  for (let k = 1; k < keys.length; k++) {
    const a = keys[k - 1],
      b = keys[k];
    for (let i = 0; i < 8; i++) {
      const u = i / 8,
        ease = b[1] > a[1] ? u * u : u * (2 - u);
      inputRange.push(a[0] + (b[0] - a[0]) * u);
      outputRange.push(a[column] + (b[column] - a[column]) * ease);
    }
  }
  inputRange.push(1);
  outputRange.push(keys[keys.length - 1][column]);
  return progress.interpolate({ inputRange, outputRange });
}
export function Wordmark({
  width,
  signal,
}: {
  width: number;
  signal?: Signal;
}) {
  const reduced = useReducedMotion();
  const springs = React.useMemo(
    () => regions.map(() => new Animated.Value(0)),
    [],
  );
  const height = (width * 107) / 274.4;
  function animate(i: number, delay = 0) {
    const progress = springs[i];
    progress.stopAnimation();
    progress.setValue(0);
    Animated.timing(progress, {
      toValue: 1,
      duration: i === 4 ? 510 : 640,
      delay,
      easing: Easing.linear,
      useNativeDriver: native,
      isInteraction: false,
    }).start();
  }
  React.useEffect(() => {
    if (!reduced)
      springs.forEach((_, i) => animate(i, i === 4 ? 105 : 640 + 105 * i));
    return () => springs.forEach((v) => v.stopAnimation());
  }, [reduced, springs]);
  const layers = React.useMemo(
    () =>
      regions.map(([left, top, right, bottom], i) => {
        const isDot = i === 4,
          progress = springs[i],
          frames = isDot ? drop : bop;
        const dx = (width * left) / 274.4,
          dy = (height * top) / 107;
        const displacement = Animated.multiply(
          curve(progress, frames, 1),
          isDot ? (4 * width) / 69.24 : height,
        );
        const lift = isDot
          ? Animated.add(
              displacement,
              Animated.multiply(
                curve(springs[1], bop, 1).interpolate({
                  inputRange: [-0.1, 0],
                  outputRange: [-6, 0],
                  extrapolate: "clamp",
                }),
                width / 69.24,
              ),
            )
          : displacement;
        const offset = signal
          ? Animated.add(lift, signal.lift[isDot ? 1 : i])
          : lift;
        const scale = (n: number) =>
          isDot && signal
            ? Animated.multiply(curve(progress, frames, n), signal.dot)
            : curve(progress, frames, n);
        return (
          <Animated.View
            key={i}
            testID={"letter-" + i}
            style={{
              position: "absolute",
              left: dx,
              top: dy,
              width: (width * (right - left)) / 274.4,
              height: (height * (bottom - top)) / 107,
              overflow: "hidden",
              transform: [
                { translateY: offset },
                { scaleX: scale(2) },
                { scaleY: scale(3) },
              ],
            }}
          >
            <Image
              source={mark}
              fadeDuration={0}
              resizeMode="stretch"
              style={{
                position: "absolute",
                left: -dx,
                top: -dy,
                width,
                height,
              }}
            />
          </Animated.View>
        );
      }),
    [springs, width, height, signal],
  );
  if (reduced)
    return (
      <Image
        accessibilityLabel="Vibe"
        source={mark}
        resizeMode="contain"
        style={{ width, height }}
      />
    );
  return (
    <Pressable
      accessibilityRole="image"
      accessibilityLabel="Vibe"
      style={{ width, height }}
      onPress={(e) => {
        const x = (e.nativeEvent.locationX * 274.4) / width;
        const index = regions.findIndex(([l, , r]) => x >= l && x < r);
        if (index >= 0) animate(index);
      }}
    >
      <View pointerEvents="none" style={{ width, height }}>
        {layers}
      </View>
    </Pressable>
  );
}
/** Header options for a bare wordmark. iOS 26 wraps header items in glass otherwise. */
export const headerMark = (
  width: number,
  signal?: Signal,
  before?: React.ReactNode,
) => ({
  headerRightBackgroundVisible: false,
  headerRight: () => (
    // The iOS navigation bar already insets its items.
    <View
      style={{
        paddingRight: native ? 0 : 16,
        flexDirection: "row",
        alignItems: "center",
        gap: 4,
      }}
    >
      {before}
      <Wordmark width={width} signal={signal} />
    </View>
  ),
});
export function Launch() {
  return (
    <View
      style={{
        flex: 1,
        backgroundColor: c.screen,
        justifyContent: "center",
        alignItems: "center",
      }}
    >
      <Wordmark width={186} />
    </View>
  );
}
export function BrandFill() {
  return (
    <>
      <Drift />
      <Bevel />
    </>
  );
}
