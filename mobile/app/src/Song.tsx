import { Key, feel, Bevel } from "./Hardware";
// Thread rows adapted from T3 Code mobile thread-list-items.tsx (ThreadRowLines,
// ThreadRowStatus). See THIRD_PARTY.md.
import React, { useCallback, useEffect, useRef, useState } from "react";
import {
  ActivityIndicator,
  Platform,
  Pressable,
  ScrollView,
  Modal,
  useWindowDimensions,
  View,
} from "react-native";
import { useFocusEffect } from "@react-navigation/native";
import {
  useAudioPlayer,
  useAudioPlayerStatus,
  setAudioModeAsync,
} from "expo-audio";
import { call } from "./connect";
import { ago, type SongEdit, type Song, type Row as ThreadRow } from "./state";
import {
  Button,
  IconButton,
  Notice,
  Row,
  Section,
  Txt,
  explain,
  s,
  type Screen,
} from "./ui";
import { Arrange, Mixer } from "./Arrange";
import { musicalPosition } from "./motion";
import { createSignal, Monitor } from "./Signal";
import { Wordmark } from "./Brand";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import ScoreScreen from "./score/ScoreScreen";
import type { ScoreResult } from "./score/types";
import { c, font, tabular } from "./theme";
import {
  icons,
  IconSkipBack,
  IconRepeat,
  IconStop,
  IconPause,
  IconPlay,
} from "./icons";
import Lyrics from "./Lyrics";
import Midi from "./Midi";
function clock(n: number) {
  return Math.floor(n / 60) + ":" + String(Math.floor(n % 60)).padStart(2, "0");
}
const tabIcons = {
  Arrange: icons.PanelLeft,
  Mixer: icons.SlidersHorizontal,
  Lyrics: icons.Mic,
  Score: icons.Music,
  Producer: icons.Message,
};
const tabs = ["Arrange", "Mixer", "Lyrics", "Score", "Producer"] as const;
function Studio({
  song,
  route,
  navigation,
  save,
}: { song: Song; save: (e: SongEdit) => Promise<void> } & Screen<"Song">) {
  const [tab, show] = useState<(typeof tabs)[number]>("Arrange");
  const [loop, repeat] = useState(false);
  const insets = useSafeAreaInsets();
  const [focus, highlight] = useState<number>();
  useEffect(() => {
    if (route.params.focusTrack != null) {
      highlight(route.params.focusTrack);
      show("Arrange");
      navigation.setParams({ focusTrack: undefined });
    }
  }, [route.params.focusTrack, navigation]);
  const player = useAudioPlayer(null, { updateInterval: 50 });
  const state = useAudioPlayerStatus(player);
  const [error, fail] = useState(""),
    [retry, set] = useState(0);
  const [editor, edit] = useState<{
    track: number | null;
    clip: number | null;
  }>();
  const { height, width } = useWindowDimensions();
  const [signal] = useState(createSignal);
  React.useLayoutEffect(
    () =>
      navigation.setOptions({
        headerRight: () => (
          <View style={{ paddingRight: 16 }}>
            <Wordmark width={width < 360 ? 72 : 82} signal={signal} />
          </View>
        ),
      }),
    [navigation, width, signal],
  );
  const resume = useRef<{ at: number; play: boolean } | null>(null);
  const [loading, wait] = useState(false);
  const time = state.currentTime || 0,
    duration = song.duration;
  const position = musicalPosition(song, time);
  const playable =
    duration > 0 &&
    (song.lyrics.length > 0 || song.tracks.some((t) => t.clips.length));
  const [mixError, mixFail] = useState("");
  useEffect(() => {
    if (!state.isLoaded || loading || !resume.current) return;
    const { at, play } = resume.current;
    resume.current = null;
    player
      .seekTo(Math.min(at, duration))
      .then(() => {
        if (play) player.play();
      })
      .catch((e) => fail(explain(e)));
  }, [state.isLoaded, loading, player, duration]);
  useEffect(() => {
    if (!playable) {
      player.pause();
      return;
    }
    let active = true;
    wait(true);
    fail("");
    call<{ path: string | number }>({
      type: "preview",
      id: song.id,
      revision: song.revision,
    })
      .then(({ path }) => {
        if (active) {
          if (player.isLoaded)
            resume.current = { at: player.currentTime, play: player.playing };
          player.replace(
            Platform.OS !== "web" &&
              typeof path === "string" &&
              path.startsWith("/")
              ? "file://" + path
              : path,
          );
        }
      })
      .catch((e) => {
        if (active) fail(explain(e));
      })
      .finally(() => {
        if (active) wait(false);
      });
    return () => {
      active = false;
    };
  }, [song.id, song.revision, retry, player, playable]);

  useFocusEffect(
    useCallback(
      () => () => {
        player.pause();
      },
      [player],
    ),
  );
  const seek = (t: number) => {
    if (state.isLoaded)
      player.seekTo(Math.min(duration, t)).catch((e) => fail(explain(e)));
  };
  async function toggle() {
    try {
      if (!playable || !player.isLoaded) return;
      if (player.playing) return player.pause();
      await setAudioModeAsync({ playsInSilentMode: true });
      if (player.currentTime >= player.duration - 0.05) await player.seekTo(0);
      player.play();
    } catch (e) {
      fail(explain(e));
    }
  }
  function mix(
    track: number,
    patch: Partial<
      Pick<Song["tracks"][number], "pan" | "muted" | "solo" | "volumeDb">
    >,
  ) {
    const { pan, muted, solo, volumeDb } = song.tracks[track];
    mixFail("");
    save({ kind: "mix", track, pan, muted, solo, volumeDb, ...patch }).catch(
      (e) => mixFail(explain(e)),
    );
  }
  function piano(track: number | null, clip: number | null) {
    player.pause();
    edit({ track, clip });
  }
  const index = focus ?? song.tracks.findIndex((t) => t.kind === "midi");
  const selected = song.tracks[index];
  const clip =
    selected?.clips.findIndex((v) => time >= v.start && time < v.end) ?? -1;
  const compact = height > 660 && song.tracks.length > 0;
  const proposal = () => {
    const { id, name, revision, bpm, updatedAt } = song;
    navigation.navigate("Thread", {
      id,
      thread: null,
      title: "New thread",
      song: name,
      item: { id, name, revision, bpm, updatedAt },
      duration,
      draft: selected ? "@" + selected.name + " (track ID " + index + ") " : "",
    });
  };
  const key = {
    backgroundColor: "#2b3043",
    borderRadius: 8,
    borderTopWidth: 1,
    borderTopColor: "#ffffff36",
    borderBottomWidth: 2,
    borderBottomColor: "#090a11",
  };
  return (
    <View
      style={{
        flex: 1,
        paddingBottom: insets.bottom,
        paddingHorizontal: Math.max(insets.left, insets.right),
        backgroundColor: c.screen,
      }}
    >
      {state.playing && <Monitor signal={signal} player={player} song={song} />}
      <View
        style={[
          s.row,
          {
            backgroundColor: c.card,
            borderWidth: 1,
            borderColor: c.border,
            borderRadius: 12,
            marginHorizontal: 7,
            padding: 5,
            gap: 5,
            marginBottom: 3,
            overflow: "hidden",
          },
        ]}
      >
        <IconButton
          icon={IconSkipBack}
          label="Return to start"
          size={35}
          glyph={23}
          style={key}
          on={() => seek(0)}
        />
        <IconButton
          icon={IconStop}
          label="Stop"
          size={35}
          glyph={23}
          style={key}
          on={() => {
            player.pause();
            seek(0);
          }}
        />
        <IconButton
          icon={state.playing ? IconPause : IconPlay}
          label={state.playing ? "Pause" : "Play"}
          size={37}
          glyph={25}
          color={c.onPrimary}
          style={{ ...key, backgroundColor: c.emerald }}
          on={toggle}
          disabled={!playable || !state.isLoaded}
        />
        <IconButton
          icon={IconRepeat}
          label={loop ? "Loop off" : "Loop on"}
          color={loop ? c.screen : c.foreground}
          size={35}
          glyph={23}
          style={[key, loop && { backgroundColor: c.primary }]}
          on={() => {
            player.loop = !loop;
            repeat(!loop);
          }}
        />
        <View style={{ flex: 1, paddingLeft: 5 }}>
          <Txt
            role="headline"
            numberOfLines={1}
            color={c.warning}
            style={tabular}
          >
            {position.bar + "." + position.unit}
          </Txt>
          <Txt role="micro" numberOfLines={1} color={c.muted} style={tabular}>
            {clock(time)} / {clock(duration)}
          </Txt>
        </View>
        {loading && width > 375 && (
          <ActivityIndicator size="small" color={c.muted} />
        )}
        <View
          style={{ alignItems: "flex-end", paddingRight: 5, maxWidth: 105 }}
        >
          <Txt role="label" numberOfLines={1} weight="bold">
            {+position.bpm.toFixed(1)} BPM
          </Txt>
          <Txt role="micro" numberOfLines={1} color={c.muted}>
            {song.key} ·{" "}
            {position.meter.numerator + "/" + position.meter.denominator}
          </Txt>
        </View>
      </View>
      {!!error && (
        <View style={s.row}>
          <View style={s.fill}>
            <Notice message={error} />
          </View>
          <Button compact label="Retry" on={() => set(retry + 1)} />
        </View>
      )}
      {!!mixError && (
        <Pressable onPress={() => mixFail("")}>
          <Notice message={mixError} />
        </Pressable>
      )}
      <View
        style={[s.row, { gap: 2, paddingHorizontal: 5, paddingVertical: 4 }]}
      >
        {tabs.map((name) => (
          <Pressable
            key={name}
            accessibilityRole="tab"
            accessibilityState={{ selected: tab === name }}
            onPress={() => {
              feel("pick");
              show(name);
            }}
            style={[
              {
                flexGrow: 1,
                height: 52,
                gap: 2,
                alignItems: "center",
                justifyContent: "center",
              },
              tab === name && key,
            ]}
          >
            {tab === name && <Bevel />}
            {React.createElement(tabIcons[name], {
              size: 22,
              color: tab === name ? c.foreground : c.muted,
            })}
            <Txt
              numberOfLines={1}
              role={width < 355 ? "caption" : "label"}
              weight="bold"
              color={tab === name ? c.foreground : c.muted}
            >
              {name}
            </Txt>
          </Pressable>
        ))}
      </View>
      {tab === "Arrange" && (
        <>
          <View
            style={[s.row, { paddingHorizontal: 8, gap: 6, marginBottom: 5 }]}
          >
            {(
              [
                ["+ MIDI", () => piano(null, null)],
                ...(selected?.kind === "midi"
                  ? [
                      [
                        "Piano roll",
                        () =>
                          piano(
                            index,
                            clip >= 0 ? clip : selected.clips.length ? 0 : null,
                          ),
                      ],
                      ["+ Clip", () => piano(index, null)],
                    ]
                  : []),
                ["Ask Producer", proposal],
              ] as [string, () => void][]
            ).map(([label, action]) => (
              <Key
                key={label}
                label={label}
                on={action}
                brand={label === "+ MIDI"}
                style={{
                  paddingHorizontal: width < 365 ? 5 : 8,
                  minHeight: 31,
                }}
              >
                {label.startsWith("+ ") && (
                  <icons.Plus
                    size={17}
                    color={label === "+ MIDI" ? c.onPrimary : c.foreground}
                  />
                )}
                <Txt
                  role="caption"
                  weight="bold"
                  color={label === "+ MIDI" ? c.onPrimary : c.foreground}
                >
                  {label.replace(/^\+ /, "")}
                </Txt>
              </Key>
            ))}
          </View>
          {song.tracks.length ? (
            <Arrange
              song={song}
              time={time}
              seek={seek}
              focus={index}
              select={highlight}
              mix={mix}
              piano={piano}
            />
          ) : (
            <View
              style={{
                flex: 1,
                alignItems: "center",
                justifyContent: "center",
                gap: 16,
              }}
            >
              <Txt role="title" weight="bold">
                Start your arrangement
              </Txt>
              <Pressable onPress={() => piano(null, null)} style={s.pill}>
                <Txt color={c.emerald}>Add a MIDI track</Txt>
              </Pressable>
              <Pressable onPress={() => show("Lyrics")} style={s.pill}>
                <Txt>Write lyrics</Txt>
              </Pressable>
            </View>
          )}
          {compact && (
            <View style={{ height: Math.min(246, Math.round(height * 0.25)) }}>
              <Mixer
                compact
                song={song}
                signal={signal}
                mix={mix}
                focus={index}
                select={highlight}
              />
            </View>
          )}
        </>
      )}
      {tab === "Mixer" && (
        <Mixer
          song={song}
          signal={signal}
          mix={mix}
          focus={index}
          select={highlight}
        />
      )}
      {tab === "Score" && (
        <ScoreScreen songId={song.id} call={(r) => call<ScoreResult>(r)} />
      )}
      {tab === "Lyrics" && (
        <Lyrics
          song={song}
          time={time}
          playing={state.playing}
          toggle={toggle}
          seek={seek}
          save={save}
        />
      )}
      {editor && (
        <Modal
          visible
          animationType="slide"
          onRequestClose={() => edit(undefined)}
        >
          <Midi
            song={song}
            {...editor}
            save={save}
            close={() => edit(undefined)}
          />
        </Modal>
      )}
      {tab === "Producer" && <Threads song={song} navigation={navigation} />}
    </View>
  );
}
function Threads({
  song,
  navigation,
}: {
  song: Song;
  navigation: Screen<"Song">["navigation"];
}) {
  const [rows, list] = useState<ThreadRow[]>(),
    [error, fail] = useState("");
  const { id, name, bpm, updatedAt, revision, duration } = song;
  useFocusEffect(
    useCallback(() => {
      let alive = true,
        timer: ReturnType<typeof setTimeout>;
      async function load() {
        try {
          const r = await call<{ threads: ThreadRow[] }>({
            type: "producer.threads",
            id,
          });
          if (alive) {
            list(r.threads);
            fail("");
          }
        } catch (e) {
          if (alive) fail(explain(e));
        }
        if (alive) timer = setTimeout(load, 4000);
      }
      void load();
      return () => {
        alive = false;
        clearTimeout(timer);
      };
    }, [id]),
  );
  const open = (r?: ThreadRow) =>
    navigation.navigate("Thread", {
      id,
      thread: r?.thread ?? null,
      title: r?.title ?? "New thread",
      song: name,
      item: { id, name, bpm, updatedAt, revision },
      duration,
    });
  return (
    <ScrollView contentContainerStyle={{ paddingTop: 12, paddingBottom: 30 }}>
      <Section title="Threads">
        <Button
          compact
          light
          icon={icons.MessageSquarePlus}
          label="New thread"
          on={() => open()}
        />
      </Section>
      {!!error && <Notice message={error} />}
      {!error && !rows && <ActivityIndicator />}
      {rows?.map((r, i) => (
        <Row key={r.thread} last={i === rows.length - 1} on={() => open(r)}>
          <View style={s.row}>
            <View
              accessibilityLabel={
                r.pending
                  ? "Approval"
                  : r.busy
                    ? "Working"
                    : r.unread
                      ? "Unread"
                      : "Idle"
              }
              style={{
                width: 7,
                height: 7,
                borderRadius: 4,
                backgroundColor: r.pending
                  ? c.warning
                  : r.busy
                    ? c.sky
                    : r.unread
                      ? c.emerald
                      : "#444854",
              }}
            />
            <Txt weight="medium" numberOfLines={1} style={s.fill}>
              {r.title}
            </Txt>
            <Txt role="caption" color={c.muted}>
              {r.updatedAt ? ago(r.updatedAt) : ""}
            </Txt>
          </View>
        </Row>
      ))}
    </ScrollView>
  );
}
export default function SongScreen(props: Screen<"Song">) {
  const { id } = props.route.params;
  const saving = useRef(false),
    generation = useRef(0);
  const [song, set] = useState<Song>(),
    [error, fail] = useState(""),
    [retry, refresh] = useState(0);
  useFocusEffect(
    useCallback(() => {
      let alive = true;
      fail("");
      const fetch = ++generation.current;
      call<{ song: Song }>({ type: "song", id })
        .then((r) => {
          if (alive && generation.current === fetch) set(r.song);
        })
        .catch((e) => {
          if (alive) fail(explain(e));
        });
      return () => {
        alive = false;
      };
    }, [id, retry]),
  );
  if (error)
    return (
      <View style={s.page}>
        <Notice message={error} />
        <Button label="Retry" on={() => refresh(retry + 1)} />
      </View>
    );
  return song ? (
    <Studio
      {...props}
      song={song}
      save={async (edit) => {
        if (saving.current) throw Error("Wait for the current change to save.");
        saving.current = true;
        generation.current++;
        try {
          const r = await call<{ song: Song }>({
            type: "song.edit",
            id,
            revision: song.revision,
            edit,
          });
          set(r.song);
          if (edit.kind !== "mix") feel("success");
        } catch (e) {
          feel("error");
          throw e;
        } finally {
          saving.current = false;
        }
      }}
    />
  ) : (
    <ActivityIndicator style={s.fill} />
  );
}
