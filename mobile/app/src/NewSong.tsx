import { icons } from "./icons";
import React, { useState } from "react";
import { View, TextInput } from "react-native";
import { Txt, Button, Notice, explain, s, Sheet, type Screen } from "./ui";
import { c, font } from "./theme";
import type { Song } from "./state";
import { call } from "./connect";
export function NewSong({
  navigation,
}: {
  navigation: Screen<"Songs">["navigation"];
}) {
  const [open, show] = useState(false),
    [name, setName] = useState(""),
    [tempo, setTempo] = useState("100"),
    [busy, setBusy] = useState(false),
    [error, fail] = useState("");
  const bpm = Number(tempo),
    valid = bpm >= 30 && bpm <= 300;
  const field = {
    color: c.foreground,
    backgroundColor: c.screen,
    borderRadius: 12,
    padding: 12,
    fontSize: 17,
    fontFamily: font.medium,
  };
  async function create() {
    if (busy || !valid || !name.trim()) return;
    setBusy(true);
    fail("");
    try {
      const { song } = await call<{ song: Song }>({
        type: "song.new",
        name: name.trim(),
        bpm,
      });
      const { id, name: title, revision, updatedAt } = song;
      show(false);
      setName("");
      navigation.navigate("Song", {
        id,
        name: title,
        revision,
        updatedAt,
        bpm: song.bpm,
      });
    } catch (e) {
      fail(explain(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <View style={[s.row, { paddingHorizontal: 20, paddingVertical: 14 }]}>
      <Txt role="largeTitle" weight="bold" style={s.fill}>
        Songs
      </Txt>
      <Button
        compact
        label="New song"
        icon={icons.Plus}
        on={() => {
          fail("");
          show(true);
        }}
      />
      <Sheet
        open={open}
        close={() => {
          if (!busy) show(false);
        }}
      >
        <View style={{ gap: 12 }}>
          <Txt role="title" weight="bold">
            New song
          </Txt>
          <TextInput
            style={field}
            accessibilityLabel="Song name"
            placeholder="Song name"
            placeholderTextColor={c.muted}
            value={name}
            onChangeText={setName}
            maxLength={100}
            editable={!busy}
          />
          <View style={s.row}>
            <Txt style={s.fill}>Tempo (BPM)</Txt>
            <TextInput
              accessibilityLabel="Tempo"
              style={[field, { width: 90 }]}
              value={tempo}
              onChangeText={setTempo}
              keyboardType="number-pad"
              maxLength={3}
              editable={!busy}
            />
          </View>
          {!valid && (
            <Txt color={c.warning}>Choose a tempo from 30 to 300 BPM.</Txt>
          )}
          {!!error && <Notice message={error} />}
          <Button
            light
            label="Create song"
            on={create}
            disabled={!valid || !name.trim() || busy}
            loading={busy}
          />
        </View>
      </Sheet>
    </View>
  );
}
