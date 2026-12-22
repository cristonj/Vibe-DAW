import React, { type ComponentType } from "react";
import { View } from "react-native";
import Svg, { Path } from "react-native-svg";
import { glyphs } from "./glyphs";
import { c } from "./theme";

// Phone-only commands with no equivalent in the desktop set.
export { default as IconQrcode } from "@tabler/icons-react-native/IconQrcode";
export { default as IconExternalLink } from "@tabler/icons-react-native/IconExternalLink";
export { default as IconLogout } from "@tabler/icons-react-native/IconLogout";
export { default as IconUnlink } from "@tabler/icons-react-native/IconUnlink";

type Props = { size?: number; color?: string; strokeWidth?: number };
export type Icon = ComponentType<Props>;
type Shape = {
  d: string;
  transform?: string;
  opacity?: number;
  filled?: boolean;
  weight?: number;
};

function icon(name: keyof typeof glyphs): Icon {
  const shapes: Shape[] = glyphs[name];
  function Glyph({ size = 22, color = c.foreground, strokeWidth = 2 }: Props) {
    // A positioned layer above the key's animated fill and bevel on web and iOS.
    return (
      <View
        pointerEvents="none"
        accessible={false}
        style={{ width: size, height: size, flexShrink: 0 }}
      >
        <Svg width={size} height={size} viewBox="0 0 24 24">
          {shapes.map(({ d, transform, opacity, filled, weight = 1 }, i) => (
            <Path
              key={i}
              d={d}
              transform={transform}
              opacity={opacity ?? 1}
              fill={filled ? color : "none"}
              stroke={weight ? color : "none"}
              strokeWidth={strokeWidth * weight}
              strokeLinecap="round"
              strokeLinejoin="round"
            />
          ))}
        </Svg>
      </View>
    );
  }
  Glyph.displayName = name;
  return React.memo(Glyph);
}

export const icons = Object.fromEntries(
  (Object.keys(glyphs) as (keyof typeof glyphs)[]).map((name) => [
    name,
    icon(name),
  ]),
) as Record<keyof typeof glyphs, Icon>;

export function instrument(sound?: string) {
  switch (sound?.toLowerCase()) {
    case "keys":
      return icons.Piano;
    case "bass":
      return icons.Bass;
    case "lead":
      return icons.Lead;
    case "pad":
      return icons.Layers;
    case "strings":
    case "pluck":
    case "guitar":
      return icons.Guitar;
    case "bell":
      return icons.Bell;
    case "drums":
      return icons.Drum;
    case "audio":
      return icons.AudioLines;
    default:
      return icons.Music;
  }
}

export const {
  ArrowUp: IconArrowUp,
  Brain: IconBrain,
  Check: IconCheck,
  ChevronDown: IconChevronDown,
  ChevronRight: IconChevronRight,
  Copy: IconCopy,
  Ellipsis: IconDots,
  Music: IconMusic,
  Pause: IconPause,
  Pencil: IconPencil,
  Play: IconPlay,
  Repeat: IconRepeat,
  SkipBack: IconSkipBack,
  SkipForward: IconSkipForward,
  Stop: IconStop,
  X: IconX,
} = icons;
