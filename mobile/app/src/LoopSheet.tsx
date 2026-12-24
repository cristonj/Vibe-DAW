import React, { useState } from "react";
import { ScrollView, View } from "react-native";
import { Key } from "./Hardware";
import { barsLabel, lastBar, sectionLoops, type Loop } from "./loop";
import type { Song } from "./state";
import { Button, Sheet, Txt, s } from "./ui";
import { c, tabular } from "./theme";

function Bar({
  name,
  value,
  min,
  max,
  set,
}: {
  name: string;
  value: number;
  min: number;
  max: number;
  set: (bar: number) => void;
}) {
  return (
    <View
      accessible
      accessibilityRole="adjustable"
      accessibilityLabel={name}
      accessibilityValue={{ min, max, now: value, text: "Bar " + value }}
      accessibilityActions={[{ name: "increment" }, { name: "decrement" }]}
      onAccessibilityAction={(e) =>
        set(
          Math.max(
            min,
            Math.min(
              max,
              value + (e.nativeEvent.actionName === "increment" ? 1 : -1),
            ),
          ),
        )
      }
      style={[s.row, { gap: 8 }]}
    >
      <Txt style={s.fill}>{name}</Txt>
      <Key
        label={name + " one bar earlier"}
        disabled={value <= min}
        on={() => set(value - 1)}
        style={{ width: 44, minHeight: 42 }}
      >
        <Txt role="headline">−</Txt>
      </Key>
      <Txt style={[tabular, { minWidth: 56, textAlign: "center" }]}>
        {value}
      </Txt>
      <Key
        label={name + " one bar later"}
        disabled={value >= max}
        on={() => set(value + 1)}
        style={{ width: 44, minHeight: 42 }}
      >
        <Txt role="headline">+</Txt>
      </Key>
    </View>
  );
}
/** Chooses what repeats: the song, a section or any bars. */
export function LoopSheet({
  song,
  bar,
  on,
  range,
  choose,
  close,
}: {
  song: Song;
  /** Where the playhead is. */
  bar: number;
  on: boolean;
  range?: Loop;
  choose: (on: boolean, range?: Loop) => void;
  close: () => void;
}) {
  const end = lastBar(song),
    sections = sectionLoops(song);
  const here = Math.min(bar, end);
  const [custom, set] = useState<Loop>(
    () => range ?? { first: here, last: Math.min(end, here + 3) },
  );
  const same = (loop: Loop) =>
    on &&
    range?.first === loop.first &&
    range.last === loop.last &&
    range.name === loop.name;
  function pick(next: boolean, loop?: Loop) {
    choose(next, loop);
    close();
  }
  return (
    <Sheet open close={close}>
      <ScrollView contentContainerStyle={{ gap: 12 }}>
        <View style={s.row}>
          <Txt role="title" weight="bold" style={s.fill}>
            Loop
          </Txt>
          <Button label="Done" on={close} />
        </View>
        <View style={[s.row, { flexWrap: "wrap", gap: 8 }]}>
          <Button label="Off" selected={!on} on={() => pick(false, range)} />
          <Button
            label="Whole song"
            selected={on && !range}
            on={() => pick(true)}
          />
          {sections.map((section, i) => (
            <Button
              key={i}
              label={section.name || barsLabel(section)}
              hint={"Loop " + section.name + ", " + barsLabel(section)}
              selected={same(section)}
              on={() => pick(true, section)}
            />
          ))}
        </View>
        <Txt role="label" weight="medium" color={c.muted}>
          Any bars
        </Txt>
        <Bar
          name="From bar"
          value={custom.first}
          min={1}
          max={end}
          set={(first) => set({ first, last: Math.max(first, custom.last) })}
        />
        <Bar
          name="To bar"
          value={custom.last}
          min={1}
          max={end}
          set={(last) => set({ last, first: Math.min(last, custom.first) })}
        />
        <Button
          light
          full
          label={"Loop " + barsLabel(custom).toLowerCase()}
          on={() => pick(true, { first: custom.first, last: custom.last })}
        />
      </ScrollView>
    </Sheet>
  );
}
