import React, { useState } from "react";
import { View, ScrollView, Switch, TextInput, Pressable } from "react-native";
import { c, font } from "../theme";
import { Key } from "../Hardware";
import { Txt, Sheet, s, Button } from "../ui";
import type { ReadingRequest, ScoreResult } from "./types";

function Choices({
  title,
  items,
  selected,
  on,
}: {
  title: string;
  items: string[];
  selected: string;
  on: (item: string) => void;
}) {
  return (
    <View style={{ gap: 6 }}>
      <Txt role="label" color={c.muted}>
        {title}
      </Txt>
      <ScrollView
        horizontal
        showsHorizontalScrollIndicator={false}
        contentContainerStyle={{ gap: 6, paddingBottom: 5 }}
      >
        {items.map((item) => (
          <Key
            key={item}
            label={item}
            active={item === selected}
            on={() => on(item)}
            style={{ minHeight: 41 }}
          >
            <Txt
              role="label"
              weight="bold"
              color={item === selected ? c.foreground : c.muted}
            >
              {item}
            </Txt>
          </Key>
        ))}
      </ScrollView>
    </View>
  );
}

function Toggle({
  name,
  value,
  on,
}: {
  name: string;
  value: boolean;
  on: (v: boolean) => void;
}) {
  return (
    <View style={[s.row, { minHeight: 44 }]}>
      <Txt role="footnote" style={s.fill}>
        {name}
      </Txt>
      <Switch
        accessibilityLabel={name}
        value={value}
        onValueChange={on}
        trackColor={{ true: c.emerald, false: c.border }}
        thumbColor={value ? c.foreground : c.muted}
      />
    </View>
  );
}
export function ReadingOptions({
  score,
  options,
  apply,
  follow,
  dark,
  close,
  sections,
  jump,
}: {
  score: ScoreResult;
  options: ReadingRequest;
  apply: (options: ReadingRequest, dark: boolean, follow: boolean) => void;
  follow: boolean;
  dark: boolean;
  close: () => void;
  sections: { start: number; text: string }[];
  jump: (t: number) => void;
}) {
  const data = score.reading;
  const [draft, set] = useState(options);
  const [night, theme] = useState(dark);
  const [track, auto] = useState(follow);
  const [start, from] = useState(String(data?.first ?? 1));
  const [end, to] = useState(String(data?.last ?? 1));
  const [index, choose] = useState(score.shown?.[0] ?? score.tracks[0]?.index);
  const current = data?.parts.find((p) => p.index === index);
  const diff = draft.parts?.find((p) => p.index === index);
  const preset = data?.instruments.find(
    (p) => p.name === (diff?.instrument ?? current?.instrument),
  );
  const change = (value: NonNullable<ReadingRequest["parts"]>[number]) =>
    set({
      ...draft,
      parts: [...(draft.parts ?? []).filter((p) => p.index !== index), value],
    });
  const valid =
    !data ||
    (/^\d+$/.test(start) &&
      /^\d+$/.test(end) &&
      +start >= 1 &&
      +end >= +start &&
      +end <= data.end);
  const show = () =>
    apply(
      data ? { ...draft, first: +start, last: +end } : options,
      night,
      track,
    );
  return (
    <Sheet open close={close}>
      <View style={[s.row, { marginBottom: 12 }]}>
        <Txt weight="bold" role="headline" style={s.fill}>
          Score settings
        </Txt>
        <Button label="Cancel" compact on={close} />
        <Button compact light label="Apply" disabled={!valid} on={show} />
      </View>
      <ScrollView
        keyboardShouldPersistTaps="handled"
        contentContainerStyle={{ gap: 10, paddingBottom: 12 }}
      >
        <Toggle name="Follow playback" value={track} on={auto} />
        <Toggle name="Light paper" value={!night} on={(v) => theme(!v)} />
        {sections.length > 0 && (
          <View style={{ gap: 6 }}>
            <Txt role="label" color={c.muted}>
              Jump to section
            </Txt>
            <ScrollView
              horizontal
              contentContainerStyle={{ gap: 6, paddingBottom: 4 }}
            >
              {sections.map((v, i) => (
                <Button
                  compact
                  label={v.text}
                  key={i}
                  on={() => {
                    close();
                    jump(v.start);
                  }}
                />
              ))}
            </ScrollView>
          </View>
        )}
        {data && (
          <>
            <View style={[s.row, { gap: 8 }]}>
              <Txt role="label">Bars</Txt>
              {(
                [
                  ["First bar", start, from],
                  ["Last bar", end, to],
                ] as const
              ).map(([label, text, update], i) => (
                <React.Fragment key={label}>
                  {!!i && <Txt role="label">to</Txt>}
                  <TextInput
                    accessibilityLabel={label}
                    keyboardType="number-pad"
                    value={text}
                    onChangeText={update}
                    selectTextOnFocus
                    maxLength={7}
                    style={{
                      flex: 1,
                      height: 44,
                      backgroundColor: c.onPrimary,
                      color: c.foreground,
                      borderRadius: 7,
                      textAlign: "center",
                      fontFamily: font.bold,
                    }}
                  />
                </React.Fragment>
              ))}
              <Button
                compact
                label="All bars"
                on={() => {
                  from("1");
                  to(String(data.end));
                }}
              />
            </View>
            {!valid && (
              <Txt role="caption" color={c.warning}>
                Choose bars from 1 to {data.end}.
              </Txt>
            )}
            <Choices
              title="Grid"
              items={data.grids.map((g) => "1/" + g)}
              selected={"1/" + (draft.grid ?? data.grid)}
              on={(v) => set({ ...draft, grid: +v.slice(2) })}
            />
            {(
              [
                ["thirds", "Triplets"],
                ["concert", "Concert pitch"],
                ["names", "Note names"],
                ["fingers", "Fingering"],
                ["markers", "Section markers"],
                ["muted", "Include muted clips"],
              ] as const
            ).map(([key, name]) => (
              <Toggle
                key={key}
                name={name}
                value={draft[key] ?? data[key]}
                on={(v) => set({ ...draft, [key]: v })}
              />
            ))}
            {current && (
              <>
                <Txt role="headline" weight="bold">
                  Part settings
                </Txt>
                <ScrollView
                  horizontal
                  contentContainerStyle={{ gap: 6, paddingBottom: 4 }}
                >
                  {score.tracks.map((t) => (
                    <Key
                      label={t.name}
                      key={t.index}
                      active={t.index === index}
                      on={() => choose(t.index)}
                      style={{ minHeight: 42 }}
                    >
                      <Txt
                        role="label"
                        weight={t.index === index ? "bold" : "medium"}
                        color={t.index === index ? c.foreground : c.muted}
                      >
                        {t.name}
                      </Txt>
                    </Key>
                  ))}
                </ScrollView>
                <Choices
                  title="Instrument"
                  items={data.instruments.map((i) => i.name)}
                  selected={diff?.instrument ?? current.instrument}
                  on={(instrument) => {
                    const p = data.instruments.find(
                      (i) => i.name === instrument,
                    )!;
                    change({ index, instrument, clef: p.clef, shift: p.shift });
                  }}
                />
                <Choices
                  title="Clef"
                  items={data.clefs}
                  selected={diff?.clef ?? current.clef}
                  on={(clef) => change({ ...diff, index, clef })}
                />
                {preset && preset.tunings.length > 0 && (
                  <>
                    <Choices
                      title="Show"
                      items={data.views}
                      selected={diff?.view ?? current.view}
                      on={(view) => change({ ...diff, index, view })}
                    />
                    <Choices
                      title="Tuning"
                      items={["Automatic", ...preset.tunings]}
                      selected={
                        (diff?.instrument || (diff && "tuning" in diff)
                          ? diff?.tuning
                          : current.tuning) ?? "Automatic"
                      }
                      on={(value) =>
                        change({
                          ...diff,
                          index,
                          tuning: value === "Automatic" ? undefined : value,
                        })
                      }
                    />
                  </>
                )}
                <View style={s.row}>
                  <Txt role="footnote" style={s.fill}>
                    Written pitch
                  </Txt>
                  <Button
                    label="−"
                    hint="Lower written pitch"
                    compact
                    disabled={(diff?.shift ?? current.shift) <= -36}
                    on={() =>
                      change({
                        ...diff,
                        index,
                        shift: (diff?.shift ?? current.shift) - 1,
                      })
                    }
                  />
                  <Txt role="label">{diff?.shift ?? current.shift} st</Txt>
                  <Button
                    label="+"
                    hint="Raise written pitch"
                    compact
                    disabled={(diff?.shift ?? current.shift) >= 36}
                    on={() =>
                      change({
                        ...diff,
                        index,
                        shift: (diff?.shift ?? current.shift) + 1,
                      })
                    }
                  />
                </View>
              </>
            )}
            <Pressable
              accessibilityRole="button"
              onPress={() => apply({}, true, true)}
              style={{ paddingVertical: 14 }}
            >
              <Txt role="footnote" weight="bold">
                Restore score defaults
              </Txt>
            </Pressable>
          </>
        )}
      </ScrollView>
    </Sheet>
  );
}
