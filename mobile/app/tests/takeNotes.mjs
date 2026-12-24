import test from "node:test";
import assert from "node:assert/strict";
import {
  beatAt,
  countIn,
  openTracks,
  placeFinder,
  readTake,
  takeBeat,
  takeName,
  takePlace,
  writeTake,
} from "../src/takeNotes.ts";
const song = { bpm: 120, meter: [4, 4] };

test("a take keeps its name, mark and place in the song", () => {
  const take = {
    id: 1700000000000,
    song: "s",
    name: "Second verse",
    start: 4.5,
    beat: 9,
    seconds: 12.5,
    sent: "Vocals",
    revision: "r1",
    keep: true,
  };
  assert.deepEqual(readTake("s", take.id, writeTake(take)), take);
  assert.equal(takeName(take), "Second verse");
  assert.equal(takePlace(take, song), "Starts at bar 3.2");
  const early = { ...take, beat: undefined, start: -0.2 };
  assert.equal(takePlace(early, song), "Starts at bar 1.1");
});
test("older and damaged takes still list, without a position", () => {
  for (const text of [undefined, "", "{broken", "null", '{"start":"4"}']) {
    const take = readTake("s", 1700000000000, text);
    assert.equal(take.start, undefined);
    assert.equal(take.keep, false);
    assert.equal(takePlace(take, song), "No position");
    assert.ok(takeName(take));
  }
});
test("the place waits for both clocks to run and agree", () => {
  const find = placeFinder();
  assert.equal(find(8, 0), undefined);
  assert.equal(find(8, 0.1), undefined); // The song has not moved yet.
  assert.equal(find(8.05, 0.3), undefined);
  assert.equal(find(8.2, 0.4), undefined);
  assert.ok(Math.abs(find(8.3, 0.5) - 7.8) < 1e-9);
});
test("the count-in follows the tempo and meter at the playhead", () => {
  const mapped = {
    ...song,
    tempo: [
      { beat: 0, second: 0, bpm: 120 },
      { beat: 4, second: 2, bpm: 60 },
    ],
    meters: [{ bar: 2, start: 4, numerator: 6, denominator: 8 }],
  };
  const first = countIn(mapped, 0),
    later = countIn(mapped, 3);
  assert.deepEqual([first.clicks, first.seconds], [4, 0.5]);
  assert.deepEqual([later.clicks, later.seconds, later.beats], [6, 0.5, 3]);
  assert.deepEqual(
    later.notes.map((n) => n.start),
    [0, 0.5, 1, 1.5, 2, 2.5],
  );
});
test("a take goes to its beat, earlier by the delay, on a track with room", () => {
  const take = { id: 1, song: "s", name: "", keep: false, start: 4.5 };
  assert.equal(takeBeat(take, song), 9);
  // The beat was saved, so a new tempo doesn't move it.
  assert.equal(takeBeat({ ...take, beat: 9 }, { ...song, bpm: 90 }), 9);
  assert.ok(Math.abs(takeBeat(take, song, 100) - 8.8) < 1e-9);
  assert.equal(beatAt(song, -0.5), -1);
  assert.ok(
    Math.abs(takeBeat({ ...take, start: 0.05 }, song, 100) + 0.1) < 1e-9,
  );
  assert.equal(takeBeat({ ...take, start: undefined }, song, 100), undefined);
  const tracks = [
    { kind: "audio", clips: [{ start: 0, end: 4.5 }] },
    { kind: "audio", clips: [{ start: 5, end: 6 }] },
    { kind: "midi", clips: [] },
    { kind: "audio", clips: [] },
  ];
  assert.deepEqual(openTracks({ ...song, tracks }, 9, 3), [0, 3]);
});
