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
type Model = { id: string; name: string; efforts: string[] | null };
type Options = Choice & {
  models: Model[];
  /** Every provider that is signed in. Computers before 0.10 leave this out. */
  providers?: {
    provider: string;
    models: Model[];
  }[];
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
  const [error, fail] = useState(false),
    [retry, refresh] = useState(0);
  const [data, load] = useState<Options>(),
    [sheet, show] = useState<"Model" | "Track" | "Skill">();
  const { height } = useWindowDimensions();
  useEffect(() => {
    let active = true;
    fail(false);
    call<Options>({ type: "producer.options", id, thread })
      .then((d) => {
        if (active && d.models) load(d);
      })
      .catch(() => {
        if (active) fail(true);
      });
    return () => {
      active = false;
    };
  }, [id, thread, retry]);
  if (!data)
    return error ? (
      <Button
        label="Retry loading models"
        compact
        on={() => refresh((n) => n + 1)}
      />
    ) : (
      <Txt role="caption" color={c.muted}>
        Loading models…
      </Txt>
    );
  const { model, effort } = choice ?? data;
  const provider = choice?.provider ?? data.provider;
  const providers = data.providers?.length
    ? data.providers
    : [{ provider: data.provider, models: data.models }];
  const current = providers
    .find((p) => p.provider === provider)
    ?.models.find((m) => m.id === model);
  const pick = (provider: string, model: string, effort: string | null) =>
    setChoice({ provider, model, effort });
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
          style={{ flex: 1, minHeight: 44, justifyContent: "center" }}
          disabled={!providers.some((p) => p.models.length) || busy}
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
            style={[s.row, { gap: 3, minHeight: 44 }]}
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
          <Pressable
            style={{ minHeight: 44, justifyContent: "center" }}
            hitSlop={5}
            onPress={() => open("Skill")}
          >
            <Txt role="label" weight="medium">
              $ Skill
            </Txt>
          </Pressable>
        )}
      </View>
      <Sheet open={!!sheet} close={() => show(undefined)}>
        <View style={[s.row, { marginBottom: 10 }]}>
          <Txt weight="bold" role="headline" style={s.fill}>
            {sheet}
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
                selected={e === effort}
                on={() => pick(provider, model, e)}
              />
            ))}
          </ScrollView>
        )}
        <ScrollView
          style={{ maxHeight: height * 0.5 }}
          keyboardShouldPersistTaps="handled"
        >
          {sheet === "Model"
            ? providers.map((p) => (
                <View key={p.provider}>
                  <Txt
                    role="caption"
                    color={c.muted}
                    style={{ paddingTop: 12 }}
                  >
                    {p.provider}
                  </Txt>
                  {p.models.map((m) => (
                    <Row
                      key={m.id}
                      label={m.name}
                      chosen={p.provider === provider && m.id === model}
                      on={() => pick(p.provider, m.id, null)}
                    />
                  ))}
                </View>
              ))
            : (sheet === "Track" ? data.tracks : data.skills).map((v) => (
                <Row
                  key={v}
                  label={v.replace(/ \(track ID \d+\)/, "")}
                  on={() => {
                    insert(v);
                    show(undefined);
                  }}
                />
              ))}
        </ScrollView>
      </Sheet>
    </>
  );
}
function Row({
  label,
  chosen,
  on,
}: {
  label: string;
  chosen?: boolean;
  on: () => void;
}) {
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityState={{ selected: chosen }}
      onPress={() => {
        feel("pick");
        if (!chosen) on();
      }}
      style={{
        paddingVertical: 12,
        borderBottomColor: c.border,
        borderBottomWidth: 1,
      }}
    >
      <Txt color={chosen ? c.emerald : c.foreground}>{label}</Txt>
    </Pressable>
  );
}
