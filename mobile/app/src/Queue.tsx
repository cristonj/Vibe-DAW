import React, { useEffect, useState } from "react";
import { ScrollView, TextInput, View } from "react-native";
import { icons, IconArrowUp, IconCheck, IconPencil, IconX } from "./icons";
import { shift, waiting, type Waiting } from "./state";
import { IconButton, Notice, Sheet, Txt, explain } from "./ui";
import { c, font, type } from "./theme";

/** Messages waiting for Producer, in the order it will read them. */
export function Queue({
  queue,
  save,
  close,
}: {
  queue: string[];
  /** Missing when the computer is too old to change them. */
  save?: (was: string[], now: Waiting[]) => Promise<void>;
  close: () => void;
}) {
  const [editing, edit] = useState<number>(),
    [text, type_] = useState(""),
    [busy, wait] = useState(false),
    [error, fail] = useState("");
  const items = waiting(queue);
  const list = JSON.stringify(queue);
  // Producer may take the next message while this is open.
  useEffect(() => edit(undefined), [list]);
  async function change(now: Waiting[]) {
    if (busy || !save) return;
    wait(true);
    fail("");
    try {
      await save(queue, now);
      edit(undefined);
    } catch (e) {
      fail(explain(e));
    } finally {
      wait(false);
    }
  }
  return (
    <Sheet open close={close}>
      <Txt role="title" weight="bold">
        Up next
      </Txt>
      <Txt role="footnote" color={c.muted} style={{ marginTop: 4 }}>
        Producer starts these in order when it is free.
      </Txt>
      {!!error && (
        <View style={{ marginTop: 10 }}>
          <Notice message={error} />
        </View>
      )}
      <ScrollView
        style={{ maxHeight: 380, marginTop: 8 }}
        keyboardShouldPersistTaps="handled"
        automaticallyAdjustKeyboardInsets
      >
        {items.map((item, i) => (
          <View
            key={i}
            style={{
              paddingVertical: 6,
              borderTopWidth: i ? 1 : 0,
              borderColor: c.border,
            }}
          >
            {editing === i ? (
              <TextInput
                accessibilityLabel={"Message " + (i + 1)}
                multiline
                autoFocus
                value={text}
                onChangeText={type_}
                editable={!busy}
                keyboardAppearance="dark"
                style={{
                  color: c.foreground,
                  backgroundColor: c.screen,
                  borderRadius: 12,
                  padding: 12,
                  minHeight: 80,
                  fontFamily: font.regular,
                  fontSize: type.body.fontSize,
                  textAlignVertical: "top",
                }}
              />
            ) : (
              <Txt role="footnote" numberOfLines={4} style={{ paddingTop: 8 }}>
                {i + 1}. {item.text}
              </Txt>
            )}
            {!!save && (
              <View
                style={{ flexDirection: "row", justifyContent: "flex-end" }}
              >
                {editing === i ? (
                  <>
                    <IconButton
                      icon={IconX}
                      label="Keep the message as it was"
                      disabled={busy}
                      on={() => edit(undefined)}
                    />
                    <IconButton
                      icon={IconCheck}
                      label="Save the message"
                      disabled={busy || !text.trim()}
                      on={() =>
                        void change(
                          items.map((x) => (x === item ? { ...x, text } : x)),
                        )
                      }
                    />
                  </>
                ) : (
                  <>
                    {items.length > 1 && (
                      <IconButton
                        icon={IconArrowUp}
                        glyph={20}
                        label={"Send message " + (i + 1) + " sooner"}
                        disabled={busy || !i}
                        on={() => void change(shift(items, i, -1))}
                      />
                    )}
                    <IconButton
                      icon={IconPencil}
                      glyph={20}
                      label={"Edit message " + (i + 1)}
                      disabled={busy}
                      on={() => {
                        type_(item.text);
                        edit(i);
                      }}
                    />
                    <IconButton
                      icon={icons.Trash}
                      glyph={20}
                      label={"Remove message " + (i + 1)}
                      disabled={busy}
                      on={() => void change(items.filter((x) => x !== item))}
                    />
                  </>
                )}
              </View>
            )}
          </View>
        ))}
        {!queue.length && (
          <Txt role="footnote" color={c.muted}>
            Nothing is waiting.
          </Txt>
        )}
      </ScrollView>
    </Sheet>
  );
}
