import type { Line } from "../state";
const GAP = 0.04;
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
/** Seconds in "mm:ss.xx" or "h:mm:ss,xx", or nothing for other tags. */
function seconds(tag: string) {
  const fields = tag.trim().replace(",", ".").split(":");
  const valid = fields.every((f) => /^\d+(\.\d+)?$/.test(f));
  if (!valid || fields.length < 2 || fields.length > 3) return;
  return fields.reduce((sum, f) => sum * 60 + Number(f), 0);
}
/** Pasted lines, or timed lyrics with line and word times. The desktop reads
 * them in `src/edit/lyrics.rs`, and `tests/lrc.json` checks both. */
export function parse(text: string, start: number, length: number) {
  const lines: (Line & { timed: boolean })[] = [];
  const rows = text.replace(/^\ufeff/, "").split(/\r?\n/);
  const lrc = rows.some((r) => seconds(/^\s*\[([^\]]*)\]/.exec(r)?.[1] ?? ""));
  for (const row of rows) {
    let rest = row.trim();
    const starts: number[] = [];
    for (let tag; (tag = /^\[([^\]]*)\]\s*/.exec(rest)); ) {
      const at = seconds(tag[1]);
      if (at !== undefined) starts.push(at);
      rest = rest.slice(tag[0].length);
    }
    if (!rest || (lrc && !starts.length)) continue;
    const from = starts[0] ?? start;
    // Word times belong to the first line time. Repeats move them along.
    const words: { text: string; joined?: boolean; start: number; end?: number }[] = [];
    let plain = "";
    let last: number | undefined;
    let space = true;
    rest.split("<").forEach((part, i) => {
      let at: number | undefined = i ? undefined : from;
      if (i) {
        const close = part.indexOf(">");
        at = close < 0 ? undefined : seconds(part.slice(0, close));
        part = part.slice(close + 1);
        if (at !== undefined) {
          at = last = Math.max(at, from);
          const before = words[words.length - 1];
          if (before && before.end === undefined) before.end = at;
        }
      }
      plain += part;
      const text = part.trim();
      if (text)
        words.push({
          text,
          start: at ?? words[words.length - 1]?.start ?? from,
          ...(!space && !/^\s/.test(part) ? { joined: true } : {}),
        });
      if (part) space = /\s$/.test(part);
    });
    if (!words.length) continue;
    for (const at of starts.length ? starts : [start]) {
      const by = at - from;
      const timed = last !== undefined;
      const end = timed ? Math.max(last! + by, words.at(-1)!.start + by) : at;
      const open = words.at(-1)!.end === undefined;
      lines.push({
        start: at,
        end: timed && !open ? end : Math.max(at + length, end + GAP),
        text: timed
          ? words.map((w, i) => (i && !w.joined ? " " : "") + w.text).join("")
          : plain.trim(),
        words: timed
          ? words.map((w) => ({
              ...w,
              start: w.start + by,
              end: w.end === undefined ? NaN : w.end + by,
            }))
          : [],
        timed,
      });
      start = at + length;
    }
  }
  lines.sort((a, b) => a.start - b.start);
  return lines.map(({ timed, ...l }, i) => {
    const next = lines[i + 1]?.start;
    const sung = timed ? l.words.at(-1)!.start + GAP : l.start;
    const end = next > sung ? Math.min(l.end, next) : l.end;
    if (!timed) return spread({ ...l, end });
    return {
      ...l,
      end,
      words: l.words.map((w) => (Number.isNaN(w.end) ? { ...w, end } : w)),
    };
  });
}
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
