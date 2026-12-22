import { icons } from "./icons";
import React, { useEffect, useState } from "react";
import {
  Keyboard,
  View,
  ScrollView,
  Pressable,
  useWindowDimensions,
} from "react-native";
import { call } from "./connect";
import { c } from "./theme";
import { Txt, Sheet, s, Button } from "./ui";
import { feel } from "./Hardware";
const effortName = (e: string | null) =>
  !e
    ? "Default"
    : e === "xhigh"
      ? "Extra high"
      : e[0].toUpperCase() + e.slice(1);
export type Choice = { provider: string; model: string; effort: string | null };
type Options = Choice & {
  models: { id: string; name: string; efforts: string[] | null }[];
  tracks: string[];
  skills: string[];
};
export function ProducerTools({
  id,
  thread,
  choice,
  setChoice,
  insert,
  busy,
}: {
  id: string;
  thread: string | null;
  choice?: Choice;
  setChoice: (x: Choice | undefined) => void;
  insert: (token: string) => void;
  busy: boolean;
}) {
  const [data, load] = useState<Options>(),
    [sheet, show] = useState<"Model" | "Track" | "Skill">();
  const { height } = useWindowDimensions();
  useEffect(() => {
    let active = true;
    call<Options>({ type: "producer.options", id, thread })
      .then((d) => {
        if (active && d.models) load(d);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [id, thread]);
  if (!data) return null;
  const { model, effort } = choice ?? data;
  const current = data.models.find((m) => m.id === model);
  function open(x: typeof sheet) {
    Keyboard.dismiss();
    feel("pick");
    show(x);
  }
  return (
    <>
      <View style={[s.row, { marginBottom: 4, gap: 12, paddingHorizontal: 5 }]}>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Choose Producer model"
          style={{ flex: 1, paddingVertical: 6 }}
          disabled={!current || busy}
          onPress={() => open("Model")}
        >
          <Txt numberOfLines={1} role="caption" color={c.muted}>
            <Txt color={current ? c.emerald : c.warning} role="micro">
              ●{" "}
            </Txt>
            {current?.name ?? "Reconnect on desktop"}
            {effort ? " · " + effortName(effort) : ""}
            {current && !busy ? "  ▾" : ""}
          </Txt>
        </Pressable>
        {data.tracks.length > 0 && (
          <Pressable
            accessibilityLabel="@ Track"
            style={[s.row, { gap: 3 }]}
            hitSlop={5}
            onPress={() => open("Track")}
          >
            <icons.AtSign size={17} />
            <Txt role="label" weight="medium">
              Track
            </Txt>
          </Pressable>
        )}
        {data.skills.length > 0 && (
          <Pressable hitSlop={5} onPress={() => open("Skill")}>
            <Txt role="label" weight="medium">
              $ Skill
            </Txt>
          </Pressable>
        )}
      </View>
      <Sheet open={!!sheet} close={() => show(undefined)}>
        <View style={[s.row, { marginBottom: 10 }]}>
          <Txt weight="bold" role="headline" style={s.fill}>
            {sheet === "Model" ? data.provider : sheet}
          </Txt>
          <Button label="Done" compact on={() => show(undefined)} />
        </View>
        {sheet === "Model" && !!current?.efforts?.length && (
          <ScrollView
            horizontal
            showsHorizontalScrollIndicator={false}
            contentContainerStyle={{
              gap: 8,
              paddingHorizontal: 24,
              paddingTop: 4,
              paddingBottom: 14,
            }}
            style={{ flexGrow: 0, marginHorizontal: -24 }}
          >
            {[null, ...current.efforts].map((e) => (
              <Button
                key={e ?? "default"}
                label={effortName(e)}
                compact
                light={e === effort}
                on={() =>
                  setChoice({ provider: data.provider, model, effort: e })
                }
              />
            ))}
          </ScrollView>
        )}
        <ScrollView
          style={{ maxHeight: height * 0.5 }}
          keyboardShouldPersistTaps="handled"
        >
          {(sheet === "Model"
            ? data.models.map((m) => m.id)
            : sheet === "Track"
              ? data.tracks
              : data.skills
          ).map((v, i) => (
            <Pressable
              key={v}
              onPress={() => {
                feel("pick");
                if (sheet === "Model") {
                  if (v !== model)
                    setChoice({
                      provider: data.provider,
                      model: v,
                      effort: null,
                    });
                } else {
                  insert(v);
                  show(undefined);
                }
              }}
              style={{
                paddingVertical: 12,
                borderBottomColor: c.border,
                borderBottomWidth: 1,
              }}
            >
              <Txt
                color={
                  sheet === "Model" && model === v ? c.emerald : c.foreground
                }
              >
                {sheet === "Model"
                  ? data.models[i].name
                  : v.replace(/ \(track ID \d+\)/, "")}
              </Txt>
            </Pressable>
          ))}
        </ScrollView>
      </Sheet>
    </>
  );
}
