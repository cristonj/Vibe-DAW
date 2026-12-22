import type { Line } from "../state";
export type Word = Line["words"][number];
export function groups(words: Word[]) {
  const out: Word[][] = [];
  for (const w of words)
    if (w.joined && out.length) out[out.length - 1].push(w);
    else out.push([w]);
  return out;
}
export function retime(line: Line, start: number, end: number): Line {
  const map = (t: number) =>
    start + ((t - line.start) * (end - start)) / (line.end - line.start);
  return {
    ...line,
    start,
    end,
    words: line.words.map((w) => ({
      ...w,
      start: map(w.start),
      end: map(w.end),
    })),
  };
}
export function spread(line: Line) {
  const words: Word[] = line.words.length
    ? line.words
    : line.text
        .trim()
        .split(/\s+/)
        .filter(Boolean)
        .map((text) => ({ text, start: 0, end: 0 }));
  const at = (i: number) =>
    line.start + ((line.end - line.start) * i) / words.length;
  return {
    ...line,
    words: words.map((w, i) => ({ ...w, start: at(i), end: at(i + 1) })),
  };
}
export function rewrite(line: Line, text: string): Line {
  const old = groups(line.words);
  let cursor = 0;
  const matches = text
    .trim()
    .split(/\s+/)
    .filter(Boolean)
    .map((token) => {
      const index = old.findIndex(
        (g, i) => i >= cursor && g.map((w) => w.text).join("") === token,
      );
      if (index >= 0) cursor = index + 1;
      return index < 0 ? [{ text: token, start: NaN, end: NaN }] : old[index];
    })
    .flat();
  // Fill gaps between unchanged words, redistributing only if there is no room.
  for (let i = 0; i < matches.length;) {
    if (Number.isFinite(matches[i].start)) {
      i++;
      continue;
    }
    let j = i + 1;
    while (j < matches.length && !Number.isFinite(matches[j].start)) j++;
    const from = matches[i - 1]?.end ?? line.start,
      to = matches[j]?.start ?? line.end;
    if (to <= from) return spread({ ...line, text, words: matches });
    const step = (to - from) / (j - i);
    for (let k = i; k < j; k++)
      matches[k] = {
        ...matches[k],
        start: from + step * (k - i),
        end: from + step * (k - i + 1),
      };
    i = j;
  }
  return { ...line, text, words: matches };
}
export function split(w: Word, n: number): Word[] {
  const letters = Array.from(w.text);
  if (n <= 0 || n >= letters.length) return [w];
  const mid = w.start + ((w.end - w.start) * n) / letters.length;
  return [
    { ...w, end: mid, text: letters.slice(0, n).join("") },
    { text: letters.slice(n).join(""), joined: true, start: mid, end: w.end },
  ];
}
export function parse(text: string, start: number, length: number) {
  const lines: Line[] = [];
  for (const row of text.split(/\r?\n/)) {
    const tags = [...row.matchAll(/\[(\d+):(\d+(?:\.\d+)?)\]/g)];
    const body = row.replace(/\[\d+:\d+(?:\.\d+)?\]/g, "").trim();
    if (!body || /^\[.*\]$/.test(body)) continue;
    for (const tag of tags.length ? tags : [null]) {
      const at = tag ? Number(tag[1]) * 60 + Number(tag[2]) : start;
      lines.push({ start: at, end: at + length, text: body, words: [] });
      start = at + length;
    }
  }
  lines.sort((a, b) => a.start - b.start);
  return lines.map((l, i) =>
    spread({
      ...l,
      end:
        lines[i + 1]?.start > l.start
          ? Math.min(l.end, lines[i + 1].start)
          : l.end,
    }),
  );
}
export function cue(lines: Line[], time: number, beat: number) {
  let index = 0;
  while (index + 1 < lines.length && lines[index + 1].start <= time) index++;
  const l = lines[index];
  let release = l.start,
    target = lines[index + 1]?.start;
  if (time < l.start) {
    target = l.start;
    release = 0;
  } else if (!l.words.length) release = l.end;
  else
    for (const w of l.words) {
      if (w.start > time) {
        target = w.start;
        break;
      }
      release = Math.max(release, w.end);
    }
  return {
    index,
    rest:
      target !== undefined && time >= release && target - release >= beat / 2
        ? Math.ceil((target - time) / beat)
        : 0,
  };
}
