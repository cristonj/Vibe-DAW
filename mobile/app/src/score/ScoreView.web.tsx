import React from "react";
import html from "./osmdHtml";

export default function ScoreView({
  musicxml,
  dark = false,
}: {
  musicxml: string;
  dark?: boolean;
}) {
  // Render the same offline page as iOS in a sandbox without origin access.
  const xml = JSON.stringify(musicxml).replace(/</g, "\\u003c");
  const source = html.replace(
    "</body>",
    () => `<script>window.showScore(${xml},${dark})</script></body>`,
  );
  return (
    <iframe
      title="Sheet music"
      sandbox="allow-scripts"
      srcDoc={source}
      style={{ width: "100%", height: "100%", border: 0 }}
    />
  );
}
