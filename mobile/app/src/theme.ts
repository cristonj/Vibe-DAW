// Adapted from T3 Code mobile: generated-uniwind-themes.css (dark theme),
// lib/typography.ts, lib/designTokens.ts and global.css. See THIRD_PARTY.md.
import { Platform, type TextStyle } from "react-native";
// Mirrors src/skin/theme.rs and the desktop Producer composer.
export const c = {
  screen: "#10121d",
  sheet: "#161827",
  card: "#191c2b",
  groupedCard: "#232739",
  composer: "#181b2a",
  composerBorder: "#3f445b",
  foreground: "#f6f8ff",
  muted: "#aeb7d2",
  border: "#33394e",
  borderSubtle: "#ffffff16",
  subtle: "#232739",
  selected: "#464c60",
  selectedBorder: "#7a83a2",
  emphasis: "#3e455c",
  rowHover: "#282e41",
  disabled: "#ffffff1f",
  primary: "#e8eaf0",
  onPrimary: "#06070d",
  danger: "#40192e",
  onDanger: "#ff3d93",
  warning: "#ffa119",
  sky: "#10c1ff",
  emerald: "#0deba5",
  bubble: "#413660",
  glass: "rgba(28,32,49,.89)",
  backdrop: "rgba(3,4,9,.55)",
} as const;
export const font = {
  regular: "DMSans-Regular",
  medium: "DMSans-Medium",
  bold: "DMSans-Bold",
  mono: Platform.OS === "ios" ? "ui-monospace" : "monospace",
} as const;
export const type = {
  micro: { fontSize: 12, lineHeight: 15 },
  caption: { fontSize: 12, lineHeight: 16 },
  label: { fontSize: 13, lineHeight: 17 },
  footnote: { fontSize: 14, lineHeight: 19 },
  body: { fontSize: 16, lineHeight: 23 },
  headline: { fontSize: 18, lineHeight: 23 },
  title: { fontSize: 21, lineHeight: 28 },
  largeTitle: { fontSize: 26, lineHeight: 32 },
  display: { fontSize: 32, lineHeight: 39, letterSpacing: -1.25 },
} as const;
/** DM Sans has no tabular figures, so ticking numbers use the system font. */
export const tabular: TextStyle = {
  fontFamily: Platform.OS === "ios" ? "System" : "sans-serif",
  fontWeight: "500",
  fontVariant: ["tabular-nums"],
};
