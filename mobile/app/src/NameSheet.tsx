import React, { useState } from "react";
import { TextInput, View } from "react-native";
import { Button, Notice, Sheet, Txt, explain } from "./ui";
import { c, font } from "./theme";

/** Asks for one name. Stays open with the text when saving fails. */
export function NameSheet({
  title,
  label,
  value,
  action,
  empty = false,
  save,
  close,
}: {
  title: string;
  label: string;
  value: string;
  action: string;
  /** Whether no name is fine too. */
  empty?: boolean;
  save: (name: string) => Promise<void> | void;
  close: () => void;
}) {
  const [name, set] = useState(value),
    [busy, wait] = useState(false),
    [error, fail] = useState("");
  const ready = (empty || !!name.trim()) && !busy;
  async function submit() {
    if (!ready) return;
    wait(true);
    fail("");
    try {
      await save(name.trim());
      close();
    } catch (e) {
      fail(explain(e));
      wait(false);
    }
  }
  return (
    <Sheet open locked={busy} close={close}>
      <Txt role="title" weight="bold" style={{ marginBottom: 12 }}>
        {title}
      </Txt>
      {/* The web draws a bare field under the sheet's blur. */}
      <View>
        <TextInput
          accessibilityLabel={label}
          placeholder={label}
          placeholderTextColor={c.muted}
          value={name}
          onChangeText={set}
          maxLength={100}
          editable={!busy}
          autoFocus
          selectTextOnFocus
          returnKeyType="done"
          keyboardAppearance="dark"
          onSubmitEditing={submit}
          style={{
            color: c.foreground,
            backgroundColor: c.screen,
            borderRadius: 12,
            padding: 12,
            marginBottom: 12,
            fontSize: 17,
            fontFamily: font.medium,
          }}
        />
      </View>
      {!!error && <Notice message={error} />}
      <Button
        light
        full
        label={action}
        disabled={!ready}
        loading={busy}
        on={submit}
      />
    </Sheet>
  );
}
