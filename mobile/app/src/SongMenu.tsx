import React, { useState } from "react";
import { View } from "react-native";
import { call } from "./connect";
import { icons, IconCopy, IconPencil } from "./icons";
import { NameSheet } from "./NameSheet";
import { copyName, type Item } from "./state";
import { Button, IconButton, Menu, Notice, Sheet, Txt, explain, s } from "./ui";
import { c } from "./theme";

/** Rename, duplicate and delete for one song in the list. */
export function SongMenu({
  item,
  names,
  reload,
}: {
  item: Item;
  names: string[];
  reload: () => Promise<void>;
}) {
  const [mode, set] = useState<"rename" | "copy" | "delete">(),
    [busy, wait] = useState(false),
    [error, fail] = useState("");
  const close = () => {
    set(undefined);
    fail("");
  };
  const { id, revision } = item;
  async function remove() {
    wait(true);
    fail("");
    try {
      await call({ type: "song.delete", id, revision });
      close();
      void reload();
    } catch (e) {
      fail(explain(e));
    } finally {
      wait(false);
    }
  }
  return (
    <>
      <Menu
        actions={[
          {
            id: "rename",
            title: "Rename",
            icon: IconPencil,
            on: () => set("rename"),
          },
          {
            id: "copy",
            title: "Duplicate",
            icon: IconCopy,
            on: () => set("copy"),
          },
          {
            id: "delete",
            title: "Delete",
            icon: icons.Trash,
            danger: true,
            on: () => set("delete"),
          },
        ]}
      >
        {(open) => (
          <IconButton
            icon={icons.Ellipsis}
            label={"Options for " + item.name}
            color={c.muted}
            on={open}
          />
        )}
      </Menu>
      {mode === "rename" && (
        <NameSheet
          title="Rename song"
          label="Song name"
          value={item.name}
          action="Rename"
          close={close}
          save={async (name) => {
            if (name !== item.name)
              await call({
                type: "song.edit",
                id,
                revision,
                edit: { kind: "rename", name },
              });
            void reload();
          }}
        />
      )}
      {mode === "copy" && (
        <NameSheet
          title="Duplicate song"
          label="Name of the copy"
          value={copyName(item.name, names)}
          action="Duplicate"
          close={close}
          save={async (name) => {
            await call({ type: "song.copy", id, name });
            void reload();
          }}
        />
      )}
      <Sheet open={mode === "delete"} locked={busy} close={close}>
        <View style={{ gap: 12 }}>
          <Txt role="title" weight="bold">
            Delete {item.name}?
          </Txt>
          <Txt color={c.muted}>
            It leaves the list on every device. The computer keeps the file in a
            folder named Deleted songs, next to your other songs.
          </Txt>
          {!!error && <Notice message={error} />}
          <View style={s.row}>
            <View style={s.fill}>
              <Button full label="Cancel" disabled={busy} on={close} />
            </View>
            <View style={s.fill}>
              <Button
                full
                danger
                label="Delete"
                loading={busy}
                disabled={busy}
                on={() => void remove()}
              />
            </View>
          </View>
        </View>
      </Sheet>
    </>
  );
}
