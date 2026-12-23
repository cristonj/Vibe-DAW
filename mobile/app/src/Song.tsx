import { Rack } from "./Rack";
import { supports } from "./connect";
import { Key, feel, Bevel, edge } from "./Hardware";
// Thread rows adapted from T3 Code mobile thread-list-items.tsx (ThreadRowLines,
// ThreadRowStatus). See THIRD_PARTY.md.
import React, { useCallback, useEffect, useRef, useState } from "react";
import {
  ActivityIndicator,
  Pressable,
  ScrollView,
  Modal,
  useWindowDimensions,
  View,
} from "react-native";
import { useFocusEffect } from "@react-navigation/native";
import { usePlayback } from "./Playback";
import { call, cachedSong, diskSong, remember } from "./connect";
import {
  refreshedSong,
  threadResults,
  ago,
  type SongEdit,
  type Song,
  type Row as ThreadRow,
} from "./state";
import {
  Button,
  EmptyState,
  IconButton,
  Notice,
  Row,
  Section,
  Search,
  Txt,
  explain,
  s,
  type Screen,
} from "./ui";
import { Arrange, Mixer } from "./Arrange";
import { musicalPosition } from "./motion";
import { createSignal, Monitor } from "./Signal";
import { headerMark } from "./Brand";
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
const transport = { width: 35, minHeight: 36, paddingHorizontal: 0 };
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
const readScore: import("./score/types").ScoreCall = (r) =>
  call<ScoreResult>(r);
const tabs = ["Arrange", "Mixer", "Lyrics", "Score", "Producer"] as const;
function Studio({
  song,
  route,
  navigation,
  save,
  verified,
  reload,
}: {
  reload: () => void;
  verified: boolean;
  song: Song;
  save: (e: SongEdit) => Promise<void>;
} & Screen<"Song">) {
  const [tab, show] = useState<(typeof tabs)[number]>("Arrange");
  const [expanded, expand] = useState(false);
  const reading = tab === "Score" && expanded;
  const [rack, setRack] = useState(false);
  const [follow, setFollow] = useState(true);
  const insets = useSafeAreaInsets();
  const [focus, highlight] = useState<number>();
  useEffect(() => {
    if (route.params.focusTrack != null) {
      highlight(route.params.focusTrack);
      show("Arrange");
      navigation.setParams({ focusTrack: undefined });
    }
  }, [route.params.focusTrack, navigation]);
  const playback = usePlayback();
  const {
    player,
    start,
    playing,
    time,
    playable,
    seek,
    toggle,
    pause,
    pending,
    loading,
    received,
    error,
    retryMix,
    loop,
    setLoop: repeat,
    bind,
  } = playback;
  useEffect(() => {
    bind(song, verified);
  }, [bind, song, verified]);
  const [editor, edit] = useState<{
    track: number | null;
    clip: number | null;
  }>();
  const { height, width, fontScale } = useWindowDimensions();
  const [signal] = useState(createSignal);
  React.useLayoutEffect(
    () =>
      navigation.setOptions({
        ...headerMark(width < 360 ? 72 : 82, signal),
        headerShown: !reading,
      }),
    [navigation, width, signal, reading],
  );
  const duration = song.duration;
  const position = musicalPosition(song, time);
  const [mixError, mixFail] = useState("");
  const mix = useCallback(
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
    },
    [song, save],
  );
  function piano(track: number | null, clip: number | null) {
    pause();
    edit({ track, clip });
  }
  const index =
    focus !== undefined && song.tracks[focus]
      ? focus
      : song.tracks.findIndex((t) => t.kind === "midi");
  const selected = song.tracks[index];
  const clip =
    selected?.clips.findIndex((v) => time >= v.start && time < v.end) ?? -1;
  const compact = fontScale < 1.25 && height > 660 && song.tracks.length > 0;
  const mixing =
    song.tracks.length > 0 &&
    (tab === "Mixer" || (tab === "Arrange" && compact));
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
    backgroundColor: c.subtle,
    borderRadius: 7,
    boxShadow: edge,
  };
  return (
    <View
      style={{
        flex: 1,
        paddingTop: reading ? insets.top : 0,
        paddingBottom: mixing ? 0 : insets.bottom,
        paddingHorizontal: Math.max(insets.left, insets.right),
        backgroundColor: c.screen,
      }}
    >
      {playing && (
        <Monitor signal={signal} player={player} start={start} song={song} />
      )}
      <View
        style={[
          s.row,
          {
            backgroundColor: c.onPrimary,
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
        <Key label="Return to start" on={() => seek(0)} style={transport}>
          <IconSkipBack size={22} />
        </Key>
        <Key
          label="Stop"
          on={() => {
            pause();
            seek(0);
          }}
          style={transport}
        >
          <IconStop size={22} />
        </Key>
        <Key
          label={pending ? "Cancel playback" : playing ? "Pause" : "Play"}
          brand={!playing}
          tone={playing ? c.primary : undefined}
          style={{ width: 40, minHeight: 40, paddingHorizontal: 0 }}
          on={toggle}
          disabled={!playable || !verified}
        >
          {pending ? (
            <ActivityIndicator color={c.onPrimary} />
          ) : playing ? (
            <IconPause size={25} color={c.onPrimary} />
          ) : (
            <IconPlay size={25} color={c.onPrimary} />
          )}
        </Key>
        <Key
          label={loop ? "Loop off" : "Loop on"}
          active={loop}
          on={() => repeat(!loop)}
          style={transport}
        >
          <IconRepeat size={22} />
        </Key>
        <View style={{ flex: 1, paddingLeft: 5 }}>
          <Txt
            role="headline"
            numberOfLines={1}
            color={c.foreground}
            style={tabular}
          >
            {position.bar + "." + position.unit}
          </Txt>
          <Txt role="micro" numberOfLines={1} color={c.muted} style={tabular}>
            {clock(time)}
            {width / fontScale >= 350 ? " / " + clock(duration) : ""}
          </Txt>
        </View>
        <View
          style={{ alignItems: "flex-end", paddingRight: 5, maxWidth: 105 }}
        >
          <Txt role="label" numberOfLines={1} weight="bold">
            {+position.bpm.toFixed(1)} BPM
          </Txt>
          <Txt role="micro" numberOfLines={1} color={c.muted}>
            {width / fontScale >= 345 ? song.key + " · " : ""}
            {position.meter.numerator + "/" + position.meter.denominator}
          </Txt>
        </View>
      </View>
      {loading && verified && (
        <View style={[s.row, { paddingHorizontal: 14, paddingVertical: 5 }]}>
          <ActivityIndicator size="small" color={c.muted} />
          <Txt role="caption" color={c.muted} style={tabular}>
            {received
              ? "Receiving mix · " + (received / 1048576).toFixed(1) + " MB"
              : "Preparing mix…"}
          </Txt>
        </View>
      )}
      {!!error && (
        <View style={s.row}>
          <View style={s.fill}>
            <Notice message={error} />
          </View>
          <Button
            compact
            label="Retry"
            on={() => (/song changed/i.test(error) ? reload() : retryMix())}
          />
        </View>
      )}
      {!!mixError && (
        <Pressable onPress={() => mixFail("")}>
          <Notice message={mixError} />
        </Pressable>
      )}
      <View
        style={[
          s.row,
          { gap: 2, paddingHorizontal: 5, paddingVertical: 4 },
          reading && { display: "none" },
        ]}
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
              maxFontSizeMultiplier={1.25}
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
          <ScrollView
            horizontal
            showsHorizontalScrollIndicator={false}
            style={{ flexGrow: 0, flexShrink: 0 }}
            contentContainerStyle={[
              s.row,
              { paddingHorizontal: 8, gap: 6, paddingBottom: 7 },
            ]}
          >
            {(
              [
                ["+ MIDI", () => piano(null, null)],
                ...(supports("rack") &&
                song.tracks.some((t) => t.kind === "midi")
                  ? [["Rack", () => setRack(true)]]
                  : []),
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
                style={{
                  paddingHorizontal: width < 365 ? 5 : 8,
                  minHeight: 44,
                }}
              >
                {label.startsWith("+ ") && (
                  <icons.Plus size={17} color={c.foreground} />
                )}
                <Txt role="caption" weight="bold" color={c.foreground}>
                  {label.replace(/^\+ /, "")}
                </Txt>
              </Key>
            ))}
          </ScrollView>
          {song.tracks.length ? (
            <Arrange
              song={song}
              time={time}
              follow={follow}
              setFollow={setFollow}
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
            <View
              style={{
                height:
                  Math.max(215, Math.min(246, Math.round(height * 0.27))) +
                  insets.bottom,
              }}
            >
              <Mixer
                compact
                inset={insets.bottom}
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
          save={save}
          inset={insets.bottom}
          song={song}
          signal={signal}
          mix={mix}
          focus={index}
          select={highlight}
        />
      )}
      {tab === "Score" && (
        <ScoreScreen
          key={song.revision}
          songId={song.id}
          call={readScore}
          bar={position.bar}
          seek={seek}
          expanded={reading}
          expand={expand}
          sections={song.sections}
          clock={song}
        />
      )}
      {tab === "Lyrics" && (
        <Lyrics
          song={song}
          time={time}
          playing={playing}
          toggle={toggle}
          seek={seek}
          save={save}
        />
      )}
      {rack && (
        <Rack
          key={song.revision}
          song={song}
          save={save}
          close={() => setRack(false)}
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
const Threads = React.memo(function Threads({
  song,
  navigation,
}: {
  song: Song;
  navigation: Screen<"Song">["navigation"];
}) {
  const [query, search] = useState("");
  const [snapshot, list] = useState<{
      threads: ThreadRow[];
      search?: boolean;
      query: string;
    }>(),
    [error, fail] = useState("");
  const { id, name, bpm, updatedAt, revision, duration } = song;
  useFocusEffect(
    useCallback(() => {
      let alive = true,
        timer: ReturnType<typeof setTimeout>;
      async function load() {
        try {
          const r = await call<{ threads: ThreadRow[]; search?: boolean }>({
            type: "producer.threads",
            includeArchived: true,
            query,
            id,
          });
          if (alive) {
            list({ ...r, query });
            fail("");
          }
        } catch (e) {
          if (alive) fail(explain(e));
        }
        if (alive) timer = setTimeout(load, 4000);
      }
      timer = setTimeout(load, query ? 220 : 0);
      return () => {
        alive = false;
        clearTimeout(timer);
      };
    }, [id, query]),
  );
  const rows = snapshot?.threads;
  const searching = snapshot && snapshot.query !== query;
  const results = threadResults(rows ?? [], snapshot?.search ? "" : query);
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
    <ScrollView
      automaticallyAdjustKeyboardInsets
      keyboardShouldPersistTaps="handled"
      keyboardDismissMode="on-drag"
      contentContainerStyle={{ paddingTop: 12, paddingBottom: 30 }}
    >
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
      {(snapshot || !!query) && (
        <Search
          label={
            snapshot?.search
              ? "Search threads and messages"
              : "Search threads and previews"
          }
          value={query}
          change={search}
        />
      )}
      {!error && (!rows || searching) && <ActivityIndicator />}
      {!error && !searching && rows && !results.length && (
        <EmptyState
          title={query ? "No matching threads" : "No threads yet"}
          detail={
            query
              ? "Try another search."
              : "Start a conversation about " + name + "."
          }
        />
      )}
      {!searching &&
        results.map((r, i) => (
          <React.Fragment key={r.thread}>
            {r.archived && !results[i - 1]?.archived && (
              <Section title="Archived" />
            )}
            <Row
              key={r.thread}
              last={i === results.length - 1}
              on={() => open(r)}
            >
              <View style={s.row}>
                <View
                  accessibilityLabel={
                    r.pending
                      ? "Waiting for you"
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
                {r.pinned && <icons.Bookmark size={16} color={c.muted} />}
                <Txt weight="medium" numberOfLines={1} style={s.fill}>
                  {r.title}
                </Txt>
                <Txt role="caption" color={c.muted}>
                  {r.updatedAt ? ago(r.updatedAt) : ""}
                </Txt>
              </View>
              {(r.pending || r.busy || r.preview) && (
                <Txt
                  role="footnote"
                  color={c.muted}
                  numberOfLines={2}
                  style={{ paddingLeft: 17, marginTop: 4 }}
                >
                  {r.pending
                    ? "Waiting for your answer"
                    : r.busy
                      ? "Working…"
                      : r.preview?.replace(/[*#`]/g, "")}
                </Txt>
              )}
            </Row>
          </React.Fragment>
        ))}
    </ScrollView>
  );
});
export default function SongScreen(props: Screen<"Song">) {
  return <OpenSong key={props.route.params.id} {...props} />;
}
function OpenSong(props: Screen<"Song">) {
  const { id, name, bpm, revision } = props.route.params;
  const saving = useRef(false),
    generation = useRef(0);
  const [song, set] = useState<Song | undefined>(() => cachedSong(id)),
    [error, fail] = useState(""),
    [verified, verify] = useState(false),
    [retry, refresh] = useState(0);
  useFocusEffect(
    useCallback(() => {
      const token = ++generation.current;
      const live = () => generation.current === token;
      fail("");
      verify(false);
      async function load() {
        let cached = cachedSong(id);
        const disk = cached ? undefined : diskSong(id).catch(() => undefined);
        const response = call<{ song?: Song; unchanged?: boolean }>({
          type: "song",
          id,
          knownRevision:
            supports("inserts") && cached?.tracks.some((t) => !t.effects)
              ? undefined
              : cached?.revision,
        });
        // The network and protected local storage race. A late read must never replace fresh data.
        let finished = false;
        disk?.then((value) => {
          if (live() && !finished && value?.id === id) {
            cached = value;
            set(value);
          }
        });
        try {
          const r = await response;
          if (!live()) return;
          const next = refreshedSong(cached, r);
          finished = true;
          remember(next);
          set(next);
          verify(true);
        } catch (e) {
          if (live()) fail(explain(e));
        }
      }
      void load();
      return () => {
        generation.current++;
      };
    }, [id, retry]),
  );
  const save = useCallback(
    async (edit: SongEdit) => {
      if (!song || !verified) {
        if (error) refresh((n) => n + 1);
        throw Error(
          error
            ? "Reconnecting. Your draft is here. Try saving again."
            : "Refreshing the song. Try saving again in a moment.",
        );
      }
      if (saving.current) throw Error("Wait for the current change to save.");
      saving.current = true;
      const token = generation.current;
      try {
        const r = await call<{ song: Song }>({
          type: "song.edit",
          id,
          revision: song.revision,
          edit,
        });
        if (token !== generation.current) return;
        remember(r.song);
        set(r.song);
        if (edit.kind !== "mix") feel("success");
      } catch (e) {
        feel("error");
        if (
          token === generation.current &&
          /song changed|changed this song/i.test(explain(e))
        ) {
          refresh((n) => n + 1);
          throw Error(
            edit.kind === "mix"
              ? "The mix changed. Refreshing levels. Adjust again to apply."
              : "The song changed. Refreshing now. Your draft is still here.",
          );
        }
        throw e;
      } finally {
        saving.current = false;
      }
    },
    [id, song, verified, error],
  );
  return (
    <View style={s.fill}>
      {!verified && (
        <View style={[s.row, { paddingHorizontal: 14, paddingVertical: 8 }]}>
          {!error && <ActivityIndicator color={c.muted} />}
          <View style={s.fill}>
            {!song && (
              <Txt weight="bold">
                {name} · {bpm} BPM
              </Txt>
            )}
            <Txt role="footnote" color={c.muted}>
              {error
                ? (song ? "Saved arrangement · " : "") + error
                : !song
                  ? "Opening arrangement…"
                  : song.revision !== revision
                    ? "Loading newer arrangement…"
                    : "Checking for changes…"}
            </Txt>
          </View>
          {!!error && <Button label="Retry" on={() => refresh((n) => n + 1)} />}
        </View>
      )}
      {song && (
        <Studio
          {...props}
          song={song}
          verified={verified}
          reload={() => refresh((n) => n + 1)}
          save={save}
        />
      )}
    </View>
  );
}
