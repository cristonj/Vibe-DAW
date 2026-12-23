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
const GAP = 0.04;
/** The word was held from `start` to `end`. Words after it move out of the way. */
export function holdWord(line: Line, i: number, start: number, end: number) {
  end = Math.max(start + GAP, end);
  const words = line.words.slice();
  if (i > 0)
    words[i - 1] = {
      ...words[i - 1],
      end: Math.min(words[i - 1].end, start),
    };
  words[i] = { ...words[i], start, end };
  const limit = Math.max(line.end, end + (words.length - i - 1) * 0.1);
  if (words[i + 1]?.start < end) {
    const rest = spread({
      ...line,
      start: end,
      end: limit,
      words: words.slice(i + 1),
    });
    words.splice(i + 1, rest.words.length, ...rest.words);
  }
  return { ...line, start: Math.min(start, line.start), end: limit, words };
}
/** One tap ends the word before and starts this one. One more after the last
 * word ends it. */
export function tapWord(line: Line, i: number, at: number): Line {
  const words = line.words.slice(),
    before = words[i - 1];
  if (before) {
    at = Math.max(at, before.start + GAP);
    words[i - 1] = { ...before, end: at };
  }
  const left = words.length - i;
  if (left <= 0) return { ...line, end: Math.max(line.end, at), words };
  const end = Math.max(line.end, at + left * 0.1);
  const rest = spread({ ...line, start: at, end, words: words.slice(i) });
  words.splice(i, left, ...rest.words);
  return { ...line, start: Math.min(at, line.start), end, words };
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
