import React, { useEffect, useRef, useState } from "react";
import { ActivityIndicator, Pressable, ScrollView, View } from "react-native";
import { call, supports } from "./connect";
import { Key } from "./Hardware";
import type { Song, SongEdit, RackRow } from "./state";
import {
  allChanges,
  clearRow,
  copyBar,
  rowKey,
  stepOn,
  toggleStep,
  type RackBar,
  type RackBars,
} from "./rackEdits";
import { icons, IconPause, IconPlay } from "./icons";
import { barBeat, beatTime, musicalPosition } from "./motion";
import { usePlayback } from "./Playback";
import { stepLabel } from "./spoken";
import { IconButton, Button, Sheet, Notice, Txt, explain, s } from "./ui";
import { c } from "./theme";

type Reply = { last: number; rows: RackRow[] };
/** Steps for every instrument, a bar at a time. Changes in several bars wait
 * here until they are saved together. */
export function Rack({
  song,
  save,
  close,
}: {
  song: Song;
  save: (edit: SongEdit) => Promise<void>;
  close: () => void;
}) {
  const playback = usePlayback();
  const [bar, move] = useState(() =>
      Math.max(1, musicalPosition(song, playback.time + 1e-3).bar),
    ),
    [last, end] = useState(1),
    [bars, set] = useState<RackBars>({}),
    [retry, reload] = useState(0),
    [picked, pick] = useState<string>(),
    [error, fail] = useState(""),
    [lost, lose] = useState(""),
    [busy, wait] = useState(false),
    [asking, ask] = useState(false);
  const names = song.tracks.map((t) => t.name);
  const read = (bar: number) =>
    call<Reply>({ type: "rack", id: song.id, revision: song.revision, bar });
  useEffect(() => {
    // Each saved row makes a new revision. Wait for the last one.
    if (busy) return;
    let live = true;
    lose("");
    read(bar)
      .then((r) => {
        if (!live) return;
        end(r.last);
        set((all) => ({
          ...all,
          [bar]: {
            rows: r.rows,
            edits: all[bar]?.edits ?? {},
            revision: song.revision,
          },
        }));
      })
      .catch((e) => {
        if (!live) return;
        // The song can be shorter than where the playhead was.
        if (bar > 1 && /inside this song/i.test(explain(e))) move(1);
        else lose(explain(e));
      });
    return () => {
      live = false;
    };
  }, [bar, song.id, song.revision, retry, busy]);
  const data = bars[bar],
    rows = data?.rows ?? [];
  const row = rows.find((r) => rowKey(r) === picked) ?? rows[0];
  const changes = allChanges(bars, names),
    dirty = changes.length > 0,
    edited = new Set(changes.map((change) => change.bar)).size;
  const change = (edits: RackBar["edits"]) =>
    set((all) => ({ ...all, [bar]: { ...all[bar], edits } }));
  async function commit() {
    wait(true);
    fail("");
    try {
      const fresh: Record<number, RackBar> = {};
      for (const { bar } of changes) {
        const old = bars[bar];
        fresh[bar] ??=
          old.revision === song.revision
            ? old
            : { ...old, rows: (await read(bar)).rows };
      }
      const edits = allChanges(fresh, names);
      if (supports("together")) {
        if (edits.length) await save({ kind: "all", edits });
      } else for (const edit of edits) await save(edit);
      set({});
      return true;
    } catch (e) {
      fail(explain(e));
      ask(false);
      return false;
    } finally {
      wait(false);
    }
  }
  const copying = useRef(false);
  async function carry() {
    if (!data || copying.current) return;
    copying.current = true;
    fail("");
    try {
      const next = bars[bar + 1] ?? {
        rows: (await read(bar + 1)).rows,
        edits: {},
        revision: song.revision,
      };
      set((all) => ({ ...all, [bar + 1]: copyBar(data, next, names) }));
      move(bar + 1);
    } catch (e) {
      fail(explain(e));
    } finally {
      copying.current = false;
    }
  }
  const at = beatTime(song, barBeat(song, bar));
  function hear() {
    if (playback.playing) return playback.pause();
    playback.seek(at);
    playback.toggle();
  }
  const leave = () => (dirty ? ask(true) : close());
  // Four steps to a beat, drawn in groups of four.
  const step = (i: number) => (i % 8 < 4 ? c.subtle : c.groupedCard);
  return (
    <Sheet open locked={dirty || busy} close={close}>
      <ScrollView contentContainerStyle={{ gap: 12 }}>
        <View style={[s.row, { gap: 6 }]}>
          <Txt
            role="title"
            weight="bold"
            accessibilityRole="header"
            style={s.fill}
          >
            Rack
          </Txt>
          <IconButton
            icon={playback.playing ? IconPause : IconPlay}
            label={playback.playing ? "Pause" : "Play from bar " + bar}
            disabled={!playback.playable}
            on={hear}
          />
          {dirty && (
            <Button
              light
              label="Save"
              loading={busy}
              disabled={busy}
              on={() => void commit()}
            />
          )}
          <Button label="Done" on={leave} disabled={busy} />
        </View>
        {asking && dirty && (
          <View style={{ gap: 10 }}>
            <Txt>
              {edited === 1
                ? "One bar has changes you haven’t saved."
                : edited + " bars have changes you haven’t saved."}
            </Txt>
            <View style={[s.row, { flexWrap: "wrap" }]}>
              <Button
                light
                label="Save and close"
                on={() => void commit().then((saved) => saved && close())}
              />
              <Button danger label="Discard" on={close} />
              <Button label="Keep editing" on={() => ask(false)} />
            </View>
          </View>
        )}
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
            <View style={[s.row, { gap: 6 }]}>
              <IconButton
                label="Previous bar"
                icon={icons.ChevronLeft}
                disabled={busy || bar === 1}
                on={() => move(bar - 1)}
              />
              <Txt style={[s.fill, { textAlign: "center" }]} weight="medium">
                Bar {bar} of {last}
              </Txt>
              <IconButton
                label="Next bar"
                icon={icons.ChevronRight}
                disabled={busy || bar >= last}
                on={() => move(bar + 1)}
              />
            </View>
            <View>
              {rows.map((r) => {
                const on = r === row,
                  track = song.tracks[r.track],
                  name = track?.name ?? "";
                const hits = r.hits.map((_, i) =>
                  stepOn(data.edits, r, name, i),
                );
                const count = hits.filter(Boolean).length;
                return (
                  <Pressable
                    key={rowKey(r)}
                    accessibilityRole="button"
                    accessibilityState={{ selected: on }}
                    accessibilityLabel={
                      name + ", " + r.name + ", " + count + " steps on"
                    }
                    onPress={() => pick(rowKey(r))}
                    style={{
                      minHeight: 44,
                      flexDirection: "row",
                      alignItems: "center",
                      gap: 8,
                      paddingHorizontal: 6,
                      borderRadius: 8,
                      backgroundColor: on ? c.emphasis : "transparent",
                    }}
                  >
                    <View style={{ width: 92 }}>
                      <Txt
                        role="label"
                        numberOfLines={1}
                        weight={on ? "bold" : "medium"}
                      >
                        {r.name}
                      </Txt>
                      <Txt role="micro" color={c.muted} numberOfLines={1}>
                        {name}
                      </Txt>
                    </View>
                    <View style={{ flex: 1, flexDirection: "row", gap: 2 }}>
                      {hits.map((hit, i) => (
                        <View
                          key={i}
                          style={{
                            flex: 1,
                            height: 20,
                            borderRadius: 3,
                            backgroundColor: hit ? track?.color : step(i),
                          }}
                        />
                      ))}
                    </View>
                  </Pressable>
                );
              })}
            </View>
            <View style={{ flexDirection: "row", flexWrap: "wrap", rowGap: 8 }}>
              {row.hits.map((_, i) => {
                const name = song.tracks[row.track]?.name ?? "",
                  active = stepOn(data.edits, row, name, i);
                return (
                  <View key={i} style={{ width: "25%", paddingHorizontal: 3 }}>
                    <Key
                      label={stepLabel(row.name, i, active)}
                      active={active}
                      disabled={busy}
                      tone={active ? song.tracks[row.track].color : undefined}
                      style={{ minHeight: 48 }}
                      on={() => change(toggleStep(data.edits, row, name, i))}
                    >
                      <Txt weight="bold" color={active ? c.onPrimary : c.muted}>
                        {i + 1}
                      </Txt>
                    </Key>
                  </View>
                );
              })}
            </View>
            <View style={[s.row, { flexWrap: "wrap", gap: 8 }]}>
              <Button
                label="Copy to next bar"
                disabled={busy || bar >= last}
                on={() => void carry()}
              />
              <Button
                label={"Clear " + row.name}
                disabled={busy}
                on={() =>
                  change(
                    clearRow(
                      data.edits,
                      row,
                      song.tracks[row.track]?.name ?? "",
                    ),
                  )
                }
              />
            </View>
          </>
        )}
      </ScrollView>
    </Sheet>
  );
}
