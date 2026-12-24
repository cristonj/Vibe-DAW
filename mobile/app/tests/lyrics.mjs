import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import {
  cue,
  parse,
  rewrite,
  split,
  retime,
  groups, holdWord, tapWord } from "../src/lyrics/model.ts";
test("plain paste and LRC use absolute seconds", () => {
  const lines = parse("[Verse]\nhello there\nagain", 4, 3);
  assert.deepEqual(
    lines.map((l) => l.start),
    [4, 7],
  );
  assert.equal(lines[0].words[1].start, 5.5);
  assert.deepEqual(
    parse("[01:02.45][00:03.00]hey", 0, 2).map((l) => l.start),
    [3, 62.45],
  );
});
test("matching syllables retain pronunciation and stress through edits and moves", () => {
  const [line] = parse("needle turns", 3, 4);
  line.words.splice(
    0,
    1,
    ...split({ ...line.words[0], say: "NEE", stress: true }, 3),
  );
  const edited = rewrite(line, "needle spins");
  assert.equal(groups(edited.words).length, 2);
  assert.deepEqual(edited.words.slice(0, 2), line.words.slice(0, 2));
  assert.equal(retime(edited, 10, 18).words[1].end, 14);
});
test("rests count down to the next syllable or line", () => {
  const lines = parse("a b\nc", 2, 4);
  lines[0].words[0].end = 3;
  lines[0].words[1].end = 5;
  assert.equal(cue(lines, 3, 0.5).rest, 2);
  assert.equal(cue(lines, 4, 0.5).rest, 0);
  assert.equal(cue(lines, 5.5, 0.5).rest, 1);
  assert.equal(cue(lines, 6, 0.5).index, 1);
});

test("one tap per word ends the word before and starts the next", () => {
  const words = ["One", "more", "side"].map((text, i) => ({
    text,
    start: 4 + i,
    end: 5 + i,
  }));
  let line = { start: 4, end: 7, text: "One more side", words };
  const times = () => line.words.map((w) => [w.start, w.end]);
  line = tapWord(line, 0, 4.2);
  assert.equal(line.words[0].start, 4.2);
  line = tapWord(line, 1, 4.8);
  line = tapWord(line, 2, 5.5);
  assert.deepEqual(times(), [
    [4.2, 4.8],
    [4.8, 5.5],
    [5.5, 7],
  ]);
  line = tapWord(line, 3, 6.4);
  assert.deepEqual(times()[2], [5.5, 6.4]);
  // Late taps push the line out, and a double tap still leaves a word.
  line = tapWord(tapWord(line, 1, 8), 2, 8);
  assert.ok(line.words.every((w) => w.end > w.start));
  assert.ok(line.end >= line.words[2].end);
});
test("holding a word keeps its timing and moves only what it covers", () => {
  const line = {
    start: 0,
    end: 3,
    text: "a b c",
    words: [0, 1, 2].map((n) => ({ text: "abc"[n], start: n, end: n + 1 })),
  };
  const next = holdWord(line, 1, 0.8, 1.6);
  assert.deepEqual(
    next.words.map((w) => [w.start, w.end]),
    [
      [0, 0.8],
      [0.8, 1.6],
      [2, 3],
    ],
  );
  assert.equal(holdWord(line, 1, 1, 2.5).words[2].start, 2.5);
});

test("the phone and the desktop read the same timed lyrics", () => {
  const file = new URL("./lrc.json", import.meta.url);
  for (const { name, lrc, lines } of JSON.parse(readFileSync(file, "utf8")).cases) {
    const read = parse(lrc, 0, 2);
    assert.equal(read.length, lines.length, name);
    read.forEach((line, i) => {
      const want = lines[i];
      const near = (a, b) => assert.ok(Math.abs(a - b) < 1e-6, `${name}: ${a} is not ${b}`);
      near(line.start, want.start);
      assert.equal(line.text, want.text, name);
      if (!want.words.length) return;
      assert.equal(line.words.length, want.words.length, name);
      line.words.forEach((w, j) => {
        const [text, start, end, joined] = want.words[j];
        assert.equal(w.text, text, name);
        near(w.start, start);
        if (end !== null) near(w.end, end);
        else assert.ok(w.end > w.start, name);
        assert.equal(Boolean(w.joined), joined, name);
      });
    });
  }
});
