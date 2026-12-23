import React, { useEffect, useState } from "react";
import { ScrollView, View, ActivityIndicator } from "react-native";
import { call } from "./connect";
import { usageTotals, type UsageRow } from "./state";
import { Key } from "./Hardware";
import { Button, Sheet, Notice, Txt, explain, s } from "./ui";
import { c, tabular } from "./theme";
export function Usage({ close }: { close: () => void }) {
  const [data, set] = useState<{ days: number; rows: UsageRow[] }[]>(),
    [error, fail] = useState(""),
    [retry, reload] = useState(0),
    [index, pick] = useState(0);
  useEffect(() => {
    let live = true;
    fail("");
    call<{ spans: typeof data }>({ type: "usage" })
      .then((r) => {
        if (live) set(r.spans);
      })
      .catch((e) => {
        if (live) fail(explain(e));
      });
    return () => {
      live = false;
    };
  }, [retry]);
  const rows = data?.[index]?.rows ?? [],
    total = usageTotals(rows);
  return (
    <Sheet open close={close}>
      <ScrollView contentContainerStyle={{ gap: 15 }}>
        <Txt role="title" weight="bold">
          Settings · Producer usage
        </Txt>
        <Txt color={c.muted} role="footnote">
          Counted by Vibe on your computer, across all projects.
        </Txt>
        {error ? (
          <>
            <Notice message={error} />
            <Button label="Retry" on={() => reload(retry + 1)} />
          </>
        ) : !data ? (
          <ActivityIndicator />
        ) : (
          <>
            <View style={[s.row, { flexWrap: "wrap" }]}>
              {data.map(({ days }, i) => {
                const label = days ? days + " days" : "All time";
                return (
                  <Key
                    key={days}
                    label={label}
                    active={i === index}
                    style={{ minHeight: 44, paddingHorizontal: 12 }}
                    on={() => pick(i)}
                  >
                    <Txt
                      role="footnote"
                      weight={index === i ? "bold" : "medium"}
                      color={index === i ? c.foreground : c.muted}
                    >
                      {label}
                    </Txt>
                  </Key>
                );
              })}
            </View>
            {!rows.length ? (
              <Txt>No messages in this period.</Txt>
            ) : (
              <>
                <Txt weight="medium" style={tabular}>
                  {total.turns.toLocaleString()} messages ·{" "}
                  {total.tokens.toLocaleString()} tokens
                </Txt>
                {rows.map((row) => (
                  <View key={row.provider} style={s.card}>
                    <Txt weight="bold">{row.provider}</Txt>
                    <Txt role="footnote" style={tabular}>
                      {row.turns.toLocaleString()} messages ·{" "}
                      {(row.input + row.output).toLocaleString()} tokens
                    </Txt>
                    <Txt role="label" color={c.muted}>
                      {row.input.toLocaleString()} in ·{" "}
                      {row.cached.toLocaleString()} cached ·{" "}
                      {row.output.toLocaleString()} out
                    </Txt>
                  </View>
                ))}
              </>
            )}
          </>
        )}
        <Button full label="Done" on={close} />
      </ScrollView>
    </Sheet>
  );
}
