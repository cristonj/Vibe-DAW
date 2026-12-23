import test from "node:test";
import assert from "node:assert/strict";
import { initial, repeat, quantize, wav } from "../src/midi/model.ts";
const song = {
  bpm: 120,
  meter: [6, 8],
  tracks: [
    {
      name: "Bass",
      kind: "midi",
      clips: [
        {
          name: "Verse",
          start: 3,
          end: 4.5,
          notes: [
            { pitch: 40, start: 3.25, end: 3.75, velocity: 0.7 },
            {
              pitch: 42,
              start: 4,
              end: 4.25,
              beat: 2.12,
              duration: 0.32,
              velocity: 0.5,
            },
          ],
        },
      ],
    },
  ],
};
test("relative timing uses host beats when present and seconds otherwise", () => {
  const e = initial(song, 0, 0);
  assert.equal(e.startBeat, 6);
  assert.equal(e.beats, 3);
  assert.deepEqual(
    e.notes.map((n) => [n.index, n.start, n.duration]),
    [
      [0, 0.5, 1],
      [1, 2.12, 0.32],
    ],
  );
  assert.equal(initial(song, 0, null).startBeat, 9);
  assert.equal(initial(song, null, null).startBeat, 0);
});
test("repeat creates new notes and quantize keeps source identities", () => {
  const e = initial(song, 0, 0);
  const copy = repeat(quantize(e, 0.5));
  assert.equal(copy.beats, 6);
  assert.deepEqual(
    copy.notes.map((n) => [n.start, n.index]),
    [
      [0.5, 0],
      [2, 1],
      [3.5, undefined],
      [5, undefined],
    ],
  );
  assert.equal(e.notes[1].start, 2.12);
});
test("all instruments render mono PCM with leading silence and audible notes", () => {
  const e = initial(song, 0, 0);
  for (const sound of ["keys", "drums", "bass", "strings"]) {
    const data = wav(e.notes, sound, 120, 3);
    assert.equal(Buffer.from(data.subarray(0, 4)).toString(), "RIFF");
    assert.equal(data.length, 44 + 24000 * 3);
    assert.ok(data.subarray(44, 12044).every((v) => v === 0));
    assert.ok(data.subarray(12044).some((v) => v !== 0));
  }
});

test("older hosts without clip beats follow tempo changes and new clips use the active meter", () => {
  const mapped = {
    ...song,
    tempo: [
      { beat: 0, second: 0, bpm: 120 },
      { beat: 6, second: 3, bpm: 60 },
    ],
    meters: [{ bar: 3, start: 6, numerator: 4, denominator: 4 }],
  };
  const e = initial(mapped, 0, 0);
  assert.deepEqual(
    [e.startBeat, e.beats, e.notes[0].start, e.notes[0].duration],
    [6, 1.5, 0.25, 0.5],
  );
  const next = initial(mapped, 0, null);
  assert.deepEqual([next.startBeat, next.beats], [10, 4]);
});
