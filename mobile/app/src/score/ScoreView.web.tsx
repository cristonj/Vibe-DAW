import React, { useEffect, useRef, useState } from "react";
import html from "./osmdHtml";
import type { ViewerProps } from "./types";

export default function ScoreView({
  musicxml,
  dark = false,
  zoom = 100,
  index = -1,
  follow = false,
  onBar,
}: ViewerProps) {
  const frame = useRef<HTMLIFrameElement>(null);
  const [ready, setReady] = useState(false);
  const [error, fail] = useState("");
  useEffect(() => {
    const receive = (event: MessageEvent) => {
      if (!frame.current || event.source !== frame.current.contentWindow)
        return;
      const data = event.data?.score;
      if (data?.type === "bar") onBar?.(data.index);
      if (data?.type === "error") fail(data.message);
    };
    window.addEventListener("message", receive);
    return () => window.removeEventListener("message", receive);
  }, [onBar]);
  useEffect(() => {
    if (!ready) return;
    fail("");
    frame.current?.contentWindow?.postMessage(
      { type: "score", xml: musicxml, dark, zoom },
      "*",
    );
  }, [ready, musicxml, dark, zoom]);
  useEffect(() => {
    if (ready)
      frame.current?.contentWindow?.postMessage(
        { type: "cursor", index, follow },
        "*",
      );
  }, [ready, index, follow]);
  return (
    <>
      {error && <span role="alert">{error}</span>}
      <iframe
        title="Sheet music"
        ref={frame}
        sandbox="allow-scripts"
        srcDoc={html}
        onLoad={() => setReady(true)}
        style={{ width: "100%", height: "100%", border: 0 }}
      />
    </>
  );
}
