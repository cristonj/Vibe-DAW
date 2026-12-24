// Adapted from T3 Code mobile: generated-uniwind-themes.css (dark theme),
// lib/typography.ts, lib/designTokens.ts and global.css. See THIRD_PARTY.md.
import { Platform, type TextStyle } from "react-native";
// Mirrors src/skin/theme.rs and the desktop Producer composer.
export const c = {
  screen: "#0b0b0b",
  sheet: "#141414",
  card: "#191919",
  groupedCard: "#242424",
  composer: "#171717",
  composerBorder: "#454545",
  foreground: "#f8f8f8",
  muted: "#c4c4c4",
  border: "#3e3e3e",
  borderSubtle: "#ffffff16",
  subtle: "#242424",
  selected: "#4a4a4a",
  selectedBorder: "#8a8a8a",
  emphasis: "#404040",
  rowHover: "#2b2b2b",
  disabled: "#ffffff1f",
  primary: "#ececec",
  onPrimary: "#090909",
  danger: "#40192e",
  onDanger: "#ff3080",
  warning: "#ffb000",
  sky: "#14b0ff",
  emerald: "#00f09c",
  bubble: "#2b2b2b",
  glass: "rgba(28,28,28,.9)",
  backdrop: "rgba(2,2,2,.6)",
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
