import { test } from "node:test";
import assert from "node:assert/strict";
import {
  cue,
  parse,
  rewrite,
  split,
  retime,
  groups,
} from "../src/lyrics/model.ts";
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
