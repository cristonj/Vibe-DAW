import React from "react";
import { Txt } from "./ui";
import { c } from "./theme";
import { demo } from "./connect";

/** Sending is consent. Explain where the message goes without blocking the draft. */
export default function Consent() {
  if (demo) return null;
  return (
    <Txt role="caption" color={c.muted} style={{ textAlign: "center" }}>
      Sending includes song details and recent chat with the selected AI
      provider.
    </Txt>
  );
}
