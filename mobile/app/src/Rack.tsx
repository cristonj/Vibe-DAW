import React, { useEffect, useState } from "react";
import { ActivityIndicator, ScrollView, View } from "react-native";
import { call } from "./connect";
import { Key } from "./Hardware";
import { flipStep, type Song, type SongEdit, type RackRow } from "./state";
import { icons } from "./icons";
import { IconButton, Button, Sheet, Notice, Txt, explain, s } from "./ui";
import { c } from "./theme";
export function Rack({
  song,
  save,
  close,
}: {
  song: Song;
  save: (edit: SongEdit) => Promise<void>;
  close: () => void;
}) {
  const [bar, move] = useState(1),
    [retry, reload] = useState(0),
    [data, set] = useState<{ last: number; rows: RackRow[] }>(),
    [index, pick] = useState(0),
    [error, fail] = useState(""),
    [changes, edit] = useState<number[]>([]),
    [busy, wait] = useState(false);
  useEffect(() => {
    let live = true;
    set(undefined);
    fail("");
    edit([]);
    call<{ last: number; rows: RackRow[] }>({
      type: "rack",
      id: song.id,
      revision: song.revision,
      bar,
    })
      .then((r) => {
        if (live) set(r);
      })
      .catch((e) => {
        if (live) fail(explain(e));
      });
    return () => {
      live = false;
    };
  }, [bar, song.id, song.revision, retry]);
  const row = data?.rows[index],
    locked = !!changes.length || busy;
  async function commit() {
    if (!row) return;
    wait(true);
    fail("");
    try {
      await save({
        kind: "rack",
        bar,
        track: row.track,
        pitch: row.pitch,
        steps: changes,
      });
      close();
    } catch (e) {
      fail(explain(e));
    } finally {
      wait(false);
    }
  }
  return (
    <Sheet open locked={locked} close={close}>
      <ScrollView contentContainerStyle={{ gap: 14 }}>
        <View style={s.row}>
          <Txt role="title" weight="bold" style={s.fill}>
            Rack
          </Txt>
          <Button
            label={locked ? "Discard" : "Done"}
            on={close}
            disabled={busy}
          />
        </View>
        {!!error && <Notice message={error} />}
        {!data ? (
          error ? (
            <Button label="Retry" on={() => reload(retry + 1)} />
          ) : (
            <ActivityIndicator />
          )
        ) : !row ? (
          <Txt>
            No editable instruments. Add a MIDI track or unfreeze one on the
            computer.
          </Txt>
        ) : (
          <>
            <View style={s.row}>
              <IconButton
                label="Previous bar"
                icon={icons.SkipBack}
                disabled={locked || bar === 1}
                on={() => move(bar - 1)}
              />
              <Txt style={[s.fill, { textAlign: "center" }]} weight="medium">
                Bar {bar}
              </Txt>
              <IconButton
                label="Next bar"
                icon={icons.SkipForward}
                disabled={locked || bar >= data.last}
                on={() => move(bar + 1)}
              />
            </View>
            <ScrollView horizontal contentContainerStyle={{ gap: 8 }}>
              {data.rows.map((r, i) => {
                const label = song.tracks[r.track].name + " · " + r.name;
                return (
                  <Key
                    key={i}
                    label={label}
                    active={i === index}
                    disabled={locked}
                    style={{
                      minHeight: 44,
                      paddingHorizontal: 12,
                      maxWidth: 220,
                    }}
                    on={() => pick(i)}
                  >
                    <Txt
                      numberOfLines={1}
                      weight={i === index ? "bold" : "medium"}
                      color={i === index ? c.foreground : c.muted}
                    >
                      {label}
                    </Txt>
                  </Key>
                );
              })}
            </ScrollView>
            <View style={{ flexDirection: "row", flexWrap: "wrap", rowGap: 8 }}>
              {row.hits.map((hit, i) => {
                const active = hit !== changes.includes(i);
                return (
                  <View key={i} style={{ width: "25%", paddingHorizontal: 3 }}>
                    <Key
                      label={"Step " + (i + 1)}
                      active={active}
                      disabled={busy}
                      tone={active ? song.tracks[row.track].color : undefined}
                      style={{ minHeight: 48 }}
                      on={() => edit((old) => flipStep(old, i))}
                    >
                      <Txt weight="bold" color={active ? c.onPrimary : c.muted}>
                        {i + 1}
                      </Txt>
                    </Key>
                  </View>
                );
              })}
            </View>
            <Button
              light
              full
              disabled={!changes.length || busy}
              loading={busy}
              label="Save steps"
              on={commit}
            />
          </>
        )}
      </ScrollView>
    </Sheet>
  );
}
