import { barBeat, beatTime, type Clock } from "../motion";
import React, { useEffect, useRef, useState } from "react";
import { ActivityIndicator, Text, View, Pressable } from "react-native";
import { IconButton, Txt, Button, s } from "../ui";
import { c } from "../theme";
import { icons } from "../icons";
import ScorePicker from "./ScorePicker";
import ScoreView from "./ScoreView";
import type { ScoreCall, ScoreResult } from "./types";
import { supports } from "../connect";
import { Chords } from "./Chords";
import { Key } from "../Hardware";
import { ReadingOptions } from "./ReadingOptions";
import type { ReadingRequest } from "./types";
function ScoreScreen({
  songId,
  call,
  bar,
  seek,
  expanded,
  expand,
  sections,
  clock,
}: {
  songId: string;
  call: ScoreCall;
  bar: number;
  seek: (t: number) => void;
  expanded: boolean;
  expand: (v: boolean) => void;
  sections: { start: number; text: string }[];
  clock: Clock;
}) {
  const [options, configure] = useState<ReadingRequest>({});
  const [dark, theme] = useState(true);
  const [follow, auto] = useState(true);
  const [settings, open] = useState(false);
  const advanced = supports("reading");
  const [chords, toggle] = useState(false);
  const [zoom, setZoom] = useState(100);
  const [selected, select] = useState<number[] | null>(null),
    [score, set] = useState<ScoreResult>(),
    [busy, wait] = useState(true),
    [error, fail] = useState(""),
    [retry, refresh] = useState(0);
  // An inline call prop must not trigger another request on every render.
  const request = useRef(call);
  useEffect(() => {
    request.current = call;
  });
  useEffect(() => {
    set(undefined);
    select(null);
  }, [songId]);
  useEffect(() => {
    let active = true;
    wait(true);
    fail("");
    request
      .current({
        type: "score",
        id: songId,
        tracks: selected,
        reading: advanced ? options : undefined,
        chords: chords || undefined,
      })
      .then((r) => {
        if (active) set(r);
      })
      .catch((e) => {
        if (active) fail(e instanceof Error ? e.message : String(e));
      })
      .finally(() => {
        if (active) wait(false);
      });
    return () => {
      active = false;
    };
  }, [songId, selected, retry, chords, options, advanced]);
  const first = score?.reading?.first ?? 1;
  const visit = (index: number) => {
    if (!Number.isInteger(index) || index < 0) return;
    const seconds = score?.reading?.starts[index];
    if (seconds !== undefined) seek(seconds);
    else if (!advanced) seek(beatTime(clock, barBeat(clock, index + 1)));
  };
  return (
    <View style={s.fill}>
      {score && (
        <>
          <View
            style={[
              s.row,
              { gap: 2, paddingHorizontal: 6, paddingVertical: 4 },
            ]}
          >
            <IconButton
              icon={icons.SlidersHorizontal}
              label="Score settings"
              on={() => open(true)}
            />
            {supports("chords") && (
              <Key
                label="Chord diagrams"
                on={() => toggle(!chords)}
                active={chords}
                style={{ minHeight: 40, paddingHorizontal: 9 }}
              >
                <Txt
                  role="label"
                  weight="bold"
                  color={c.foreground}
                >
                  Chords
                </Txt>
              </Key>
            )}
            <View style={s.fill} />
            <IconButton
              icon={icons.ZoomOut}
              label="Zoom out"
              disabled={zoom <= 25}
              on={() => setZoom((z) => Math.max(25, z - 25))}
            />
            <Pressable
              accessibilityRole="button"
              accessibilityLabel="Reset zoom"
              onPress={() => setZoom(100)}
              style={{
                minWidth: 38,
                height: 44,
                justifyContent: "center",
                alignItems: "center",
              }}
            >
              <Txt role="caption" weight="bold">
                {zoom}%
              </Txt>
            </Pressable>
            <IconButton
              icon={icons.ZoomIn}
              label="Zoom in"
              disabled={zoom >= 200}
              on={() => setZoom((z) => Math.min(200, z + 25))}
            />
            <Key
              label={expanded ? "Show tabs" : "Hide tabs"}
              on={() => expand(!expanded)}
              style={{ minHeight: 40, paddingHorizontal: 8 }}
            >
              <Txt role="label" weight="bold">
                {expanded ? "Done" : "Focus"}
              </Txt>
            </Key>
          </View>
          {!expanded && (
            <ScorePicker
              tracks={score.tracks}
              shown={score.shown}
              selected={selected}
              onChange={select}
            />
          )}
          {settings && (
            <ReadingOptions
              score={score}
              options={options}
              follow={follow}
              dark={dark}
              sections={sections}
              jump={seek}
              close={() => open(false)}
              apply={(v, d, f) => {
                theme(d);
                auto(f);
                configure(v);
                open(false);
              }}
            />
          )}
        </>
      )}
      {error ? (
        <View style={s.page}>
          <Text style={s.error}>{error}</Text>
          <Button
            label="Reset score"
            on={() => {
              configure({});
              select(null);
              toggle(false);
              refresh(retry + 1);
            }}
          />
          <Button
            label="Retry"
            on={() => {
              if (!score) select(null);
              refresh(retry + 1);
            }}
          />
        </View>
      ) : score ? (
        <View style={[s.fill, busy && { opacity: 0.5 }]}>
          {busy && <ActivityIndicator />}
          {chords && !busy && (
            <Chords
              chords={score.chords ?? []}
              bar={bar}
              onBar={(number) => visit(number - first)}
            />
          )}
          <ScoreView
            index={bar - first}
            follow={follow}
            onBar={visit}
            zoom={zoom}
            musicxml={score.musicxml}
            dark={dark}
          />
        </View>
      ) : (
        <ActivityIndicator style={s.fill} />
      )}
    </View>
  );
}

export default React.memo(ScoreScreen);
