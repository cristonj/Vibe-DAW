import React from "react";
import { View } from "react-native";
import { Button, Sheet, Txt } from "./ui";
import { c } from "./theme";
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
      <Txt color="#b4b4b4" style={{ marginTop: 10 }}>
        Messages you send here go to Vibe on your computer. Vibe sends them,
        with this song's structure and recent conversation, to the AI provider
        connected there (such as OpenAI, Google or Anthropic) through its
        official client. Your computer's Producer settings decide whether edits apply right away or wait for you to keep them.
      </Txt>
      <View style={{ gap: 8, marginTop: 24 }}>
        <Button full light label="Continue" on={accept} />
        <Button full label="Not now" on={close} />
      </View>
    </Sheet>
  );
}
