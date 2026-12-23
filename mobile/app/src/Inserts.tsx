import React, { useRef, useState } from "react";
import { ScrollView, View, Pressable } from "react-native";
import { Key } from "./Hardware";
import { effectAmount, type Effect, type SongEdit } from "./state";
import { Button, Sheet, Notice, Txt, explain, s } from "./ui";
import { c, tabular } from "./theme";

export function Inserts({
  effects,
  name,
  track,
  save,
}: {
  effects: Effect[];
  name: string;
  track: number;
  save: (edit: SongEdit) => Promise<void>;
}) {
  const [open, set] = useState(false),
    [slot, pick] = useState<number>(),
    [error, fail] = useState("");
  const previous = useRef<Record<number, number>>({});
  async function change(i: number, amount: number) {
    if (slot !== undefined) return;
    const current = effects[i].amount!;
    if (current > 0) previous.current[i] = current;
    pick(i);
    fail("");
    try {
      await save({ kind: "insert", track, slot: i, amount });
    } catch (e) {
      fail(explain(e));
    } finally {
      pick(undefined);
    }
  }
  return (
    <>
      <Key
        label={name + " inserts"}
        on={() => {
          fail("");
          set(true);
        }}
        style={{ minHeight: 44, width: "100%" }}
      >
        <Txt role="label" weight="medium">
          Inserts
        </Txt>
      </Key>
      <Sheet open={open} locked={slot !== undefined} close={() => set(false)}>
        <ScrollView contentContainerStyle={{ gap: 12 }}>
          <Txt role="title" weight="bold">
            {name} · Inserts
          </Txt>
          {!!error && <Notice message={error} />}
          {effects.map(({ name, amount, bypass }, i) =>
            amount === undefined ? (
              <View key={i}>
                <Txt>{name}</Txt>
                <Txt role="footnote" color={c.muted}>
                  {bypass ? "Bypassed" : "On"} · Edit on computer
                </Txt>
              </View>
            ) : (
              <View key={i} style={{ gap: 5 }}>
                <View style={[s.row, { flexWrap: "wrap" }]}>
                  <Pressable
                    style={{
                      flex: 1,
                      minWidth: 112,
                      minHeight: 44,
                      justifyContent: "center",
                    }}
                    accessibilityRole="switch"
                    accessibilityLabel={name}
                    accessibilityState={{
                      checked: amount > 0,
                      disabled: slot !== undefined,
                    }}
                    disabled={slot !== undefined}
                    onPress={() =>
                      change(i, amount ? 0 : (previous.current[i] ?? 0.2))
                    }
                  >
                    <Txt weight="medium">{name}</Txt>
                    <Txt role="label" color={c.muted}>
                      {slot === i
                        ? "Saving…"
                        : amount
                          ? "On · Tap to bypass"
                          : "Bypassed · Tap to enable"}
                    </Txt>
                  </Pressable>
                  {[-1, 1].map((step) => (
                    <React.Fragment key={step}>
                      {step > 0 && (
                        <Txt style={tabular}>{Math.round(amount * 100)}%</Txt>
                      )}
                      <Key
                        label={(step > 0 ? "Increase " : "Decrease ") + name}
                        style={{ width: 44, height: 44 }}
                        disabled={
                          slot !== undefined || amount === (step > 0 ? 1 : 0)
                        }
                        on={() => change(i, effectAmount(amount, step))}
                      >
                        <Txt role="headline">{step > 0 ? "+" : "−"}</Txt>
                      </Key>
                    </React.Fragment>
                  ))}
                </View>
                <View
                  style={{
                    height: 3,
                    backgroundColor: c.border,
                    borderRadius: 2,
                  }}
                >
                  <View
                    style={{
                      height: 3,
                      borderRadius: 2,
                      width: (amount * 100 +
                        "%") as import("react-native").DimensionValue,
                      backgroundColor: c.primary,
                    }}
                  />
                </View>
              </View>
            ),
          )}
          <Button
            label="Done"
            full
            disabled={slot !== undefined}
            on={() => set(false)}
          />
        </ScrollView>
      </Sheet>
    </>
  );
}
