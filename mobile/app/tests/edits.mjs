import test from "node:test";
import assert from "node:assert/strict";
import {
  barsLabel,
  lastBar,
  loopSpan,
  loopStep,
  sectionLoops,
} from "../src/loop.ts";
import {
  boxed,
  drumName,
  duplicateNotes,
  loudness,
  moveNotes,
  removeNotes,
  stretchNotes,
} from "../src/midi/model.ts";
import {
  allChanges,
  clearRow,
  copyBar,
  stepOn,
  toggleStep,
} from "../src/rackEdits.ts";
import { copyName, shift, waiting } from "../src/state.ts";

const song = {
  bpm: 120,
  meter: [4, 4],
  duration: 16,
  sections: [
    { start: 0, text: "Verse" },
    { start: 8, text: "Chorus" },
  ],
};
test("a loop covers whole bars and stops with the song", () => {
  assert.equal(lastBar(song), 8);
  assert.deepEqual(loopSpan(song, { first: 3, last: 4 }), { from: 4, to: 8 });
  assert.deepEqual(loopSpan(song, { first: 8, last: 12 }), {
    from: 14,
    to: 16,
  });
  assert.equal(loopSpan(song, { first: 9, last: 12 }), undefined);
  assert.deepEqual(sectionLoops(song), [
    { first: 1, last: 4, name: "Verse" },
    { first: 5, last: 8, name: "Chorus" },
  ]);
  assert.equal(barsLabel({ first: 5, last: 8 }), "Bars 5–8");
  assert.equal(barsLabel({ first: 5, last: 5 }), "Bar 5");
  const span = { from: 4, to: 8 };
  assert.deepEqual(loopStep(5, span), {});
  assert.ok(Math.abs(loopStep(7.9, span).wait - 100) < 1e-6);
  assert.deepEqual(loopStep(8.02, span), { back: true });
});

const clip = {
  kind: "midi",
  beats: 4,
  notes: [
    { pitch: 60, start: 0, duration: 1, velocity: 0.5, index: 0 },
    { pitch: 64, start: 0, duration: 1, velocity: 0.5, index: 1 },
    { pitch: 67, start: 3, duration: 1, velocity: 0.5, index: 2 },
  ],
};
test("picked notes move, stretch and copy as a group", () => {
  const at = (edit) => edit.notes.map((n) => [n.pitch, n.start]);
  assert.deepEqual(at(moveNotes(clip, [0, 1], 1, 2)), [
    [62, 1],
    [66, 1],
    [67, 3],
  ]);
  // One note at the edge holds the others back.
  assert.deepEqual(at(moveNotes(clip, [0, 2], 2, 0)), at(clip));
  assert.deepEqual(at(moveNotes(clip, [0, 1, 2], 0, 90))[2], [127, 3]);
  const longer = stretchNotes(clip, [0, 2], 1, 0.5);
  assert.deepEqual(
    longer.notes.map((n) => n.duration),
    [2, 1, 1],
  );
  assert.equal(stretchNotes(clip, [0], -3, 0.5).notes[0].duration, 0.5);
  assert.deepEqual(
    loudness(clip, [1], 0.9).notes.map((n) => n.velocity),
    [0.5, 0.9, 0.5],
  );
  assert.equal(removeNotes(clip, [0, 1]).notes[0].pitch, 67);
  const twice = duplicateNotes(clip, [0, 1], 0.5);
  assert.deepEqual(twice.picks, [3, 4]);
  assert.deepEqual(at(twice.edit).slice(3), [
    [60, 1],
    [64, 1],
  ]);
  assert.ok(!("index" in twice.edit.notes[3]), "a copy is a new note");
  // Nothing falls off the end of the clip.
  assert.deepEqual(duplicateNotes(clip, [2], 0.5).picks, [2]);
  assert.deepEqual(
    boxed(clip.notes, { from: 0.5, to: 3.5, low: 62, high: 70 }),
    [1, 2],
  );
  assert.deepEqual([35, 36, 42, 54, 81].map(drumName), [
    "Kick 2",
    "Kick",
    "Hat",
    "Tambourine",
    "Open triangle",
  ]);
  assert.equal(drumName(34) ?? drumName(82), undefined);
});

test("the rack keeps changes in several bars and copies one to the next", () => {
  const names = ["Kit"];
  const row = (hits) => ({ track: 0, pitch: 36, name: "Kick", hits });
  const one = { rows: [row([true, false, false, false])], edits: {} };
  const two = { rows: [row([false, false, true, false])], edits: {} };
  one.edits = toggleStep(one.edits, one.rows[0], "Kit", 1);
  const next = copyBar(one, two, names);
  assert.deepEqual(
    [0, 1, 2, 3].map((i) => stepOn(next.edits, next.rows[0], "Kit", i)),
    [true, true, false, false],
  );
  assert.deepEqual(
    allChanges({ 1: one, 2: next }, names).map((c) => [c.bar, c.steps]),
    [
      [1, [1]],
      [2, [0, 1, 2]],
    ],
  );
  const empty = { ...one, edits: clearRow({}, one.rows[0], "Kit") };
  assert.deepEqual(allChanges({ 1: empty }, names)[0].steps, [0]);
});

test("copies get their own name and waiting messages move", () => {
  assert.equal(copyName("Last Light", []), "Last Light copy");
  const names = ["Last Light", "Last Light copy", "Last Light copy 2"];
  assert.equal(copyName("Last Light copy", names), "Last Light copy 3");
  const queue = waiting(["a", "b", "c"]);
  assert.deepEqual(
    shift(queue, 2, -1).map((q) => q.from),
    [0, 2, 1],
  );
  assert.equal(shift(queue, 0, -1), queue);
});
