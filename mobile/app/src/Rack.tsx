import React, { useEffect, useState } from "react";
import { ActivityIndicator, ScrollView, View } from "react-native";
import { call } from "./connect";
import { Key } from "./Hardware";
import type { Song, SongEdit, RackRow } from "./state";
import {
  applied,
  rackChanges,
  stepOn,
  toggleStep,
  type RackEdits,
} from "./rackEdits";
import { icons } from "./icons";
import { stepLabel } from "./spoken";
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
    [lost, lose] = useState(""),
    [edits, edit] = useState<RackEdits>({}),
    [busy, wait] = useState(false);
  useEffect(() => {
    set(undefined);
    edit({});
  }, [bar, song.id]);
  useEffect(() => {
    // Each saved row makes a new revision. Wait for the last one.
    if (busy) return;
    let live = true;
    lose("");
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
        if (live) lose(explain(e));
      });
    return () => {
      live = false;
    };
  }, [bar, song.id, song.revision, retry, busy]);
  const row = data?.rows[Math.min(index, data.rows.length - 1)];
  const instrument = row ? song.tracks[row.track]?.name : "";
  const changes = data
      ? rackChanges(
          edits,
          data.rows,
          song.tracks.map((t) => t.name),
          bar,
        )
      : [],
    locked = !!changes.length || busy;
  async function commit() {
    wait(true);
    fail("");
    try {
      for (const change of changes) {
        await save(change);
        set((d) => d && { ...d, rows: applied(d.rows, change) });
      }
      edit({});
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
        {!!(error || lost) && <Notice message={error || lost} />}
        {!data ? (
          lost ? (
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
                    disabled={busy}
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
              {row.hits.map((_, i) => {
                const active = stepOn(edits, row, instrument, i);
                return (
                  <View key={i} style={{ width: "25%", paddingHorizontal: 3 }}>
                    <Key
                      label={stepLabel(row.name, i, active)}
                      active={active}
                      disabled={busy}
                      tone={active ? song.tracks[row.track].color : undefined}
                      style={{ minHeight: 48 }}
                      on={() =>
                        edit((old) =>
                          toggleStep(old, row, instrument, i),
                        )
                      }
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
