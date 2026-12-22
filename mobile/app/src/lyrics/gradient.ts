// Match Options::color and brand_phase in the desktop prompter.
const ramps = [
  [0xa567ff, 0xff3d93, 0xffa119],
  [0x748fff, 0x44e1fa, 0x0deba5],
  [0xf6f8ff, 0xf6f8ff, 0xf6f8ff],
];

export function lineRamp(palette: number, seconds: number) {
  const colors = ramps[palette] ?? ramps[0];
  const drift = 0.5 - 0.5 * Math.cos((seconds * Math.PI) / 11);
  function color(x: number) {
    const t = Math.abs(x - drift) * 2;
    const lo = t < 1 ? 0 : 1;
    return (
      "#" +
      [16, 8, 0]
        .map((shift) => {
          const a = (colors[lo] >> shift) & 255,
            b = (colors[lo + 1] >> shift) & 255;
          const fg = (0xf6f8ff >> shift) & 255;
          return Math.round((a + (b - a) * (t - lo)) * 0.84 + fg * 0.16)
            .toString(16)
            .padStart(2, "0");
        })
        .join("")
    );
  }
  // Each press target samples its interval of the same continuous line, even
  // across wrapped rows. Include a stop wherever the reflected ramp turns.
  return (start: number, end: number) =>
    [
      start,
      ...[drift - 0.5, drift, drift + 0.5].filter((x) => x > start && x < end),
      end,
    ].map((x) => ({ offset: (x - start) / (end - start), color: color(x) }));
}
