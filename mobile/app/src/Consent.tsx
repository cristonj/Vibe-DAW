import React from "react";
import { View } from "react-native";
import { Button, Sheet, Txt } from "./ui";
import { c } from "./theme";
import type { Thread } from "./state";
/** Shown once, before the first message leaves the phone for a real computer. */
export default function Consent({
  open,
  accept,
  close,
}: {
  open: boolean;
  accept: () => void;
  close: () => void;
}) {
  return (
    <Sheet open={open} close={close}>
      <Txt accessibilityRole="header" role="title" weight="bold">
        Producer uses AI on your computer
      </Txt>
      <Txt color={c.muted} style={{ marginTop: 10 }}>
        Messages you send here go to Vibe on your computer. Vibe sends them,
        with this song's structure and recent conversation, to the AI provider
        connected there (such as OpenAI, Google or Anthropic) through its
        official client. Its edits land in the song as it works, and you can
        undo them on your computer.
      </Txt>
      <View style={{ gap: 8, marginTop: 24 }}>
        <Button full light label="Continue" on={accept} />
        <Button full label="Not now" on={close} />
      </View>
    </Sheet>
  );
}

/** Asked when recent chat came from another provider, an import or a past sign-in. */
export function Sharing({
  sharing,
  answer,
  close,
}: {
  sharing: Thread["sharing"];
  answer: (history: "share" | "skip") => void;
  close: () => void;
}) {
  // Keep the words while the sheet slides away.
  const last = React.useRef(sharing);
  if (sharing) last.current = sharing;
  const { from, to } = last.current ?? { from: null, to: "" };
  return (
    <Sheet open={!!sharing} close={close}>
      <Txt accessibilityRole="header" role="title" weight="bold">
        Share this chat with {to}?
      </Txt>
      <Txt color={c.muted} style={{ marginTop: 10 }}>
        {from
          ? "Part of this chat came from " + from + ". "
          : "This chat came from a file or an earlier sign-in. "}
        {to} always gets your message and this song. Choose whether it also gets
        the recent chat.
      </Txt>
      <View style={{ gap: 8, marginTop: 24 }}>
        <Button full light label="Share and send" on={() => answer("share")} />
        <Button full label="Send without chat" on={() => answer("skip")} />
      </View>
    </Sheet>
  );
}
