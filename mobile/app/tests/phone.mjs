import test from "node:test";
import assert from "node:assert/strict";
import {
  changeSummary,
  effectAmount,
  speechProgress,
  usageTotals,
  passage,
  clipChanged,
  library,
  refreshedSong,
  threadResults,
  visibleRange,
} from "../src/state.ts";
import { applied, rackChanges, toggleStep } from "../src/rackEdits.ts";
import {
  draftKey,
  openingText,
  readDrafts,
  withDraft,
} from "../src/drafts.ts";
import { anchorScroll, headInView, laneWidth } from "../src/view.ts";

test("unsent messages survive by song and thread, and the oldest go first", () => {
  let all = withDraft({}, draftKey("a", null), "Make it darker");
  all = withDraft(all, draftKey("a", "t1"), "Louder");
  assert.equal(all["a/new"], "Make it darker");
  assert.deepEqual(Object.keys(withDraft(all, "a/new", "  ")), ["a/t1"]);
  for (let i = 0; i < 60; i++) all = withDraft(all, "b/" + i, "x");
  assert.equal(Object.keys(all).length, 40);
  assert.ok(!("a/new" in all) && "b/59" in all);
  assert.deepEqual(readDrafts({ a: "x", b: 4 }), { a: "x" });
  assert.deepEqual(readDrafts("broken"), {});
  assert.equal(openingText("", "@Bass "), "@Bass ");
  assert.equal(openingText("Make it darker"), "Make it darker");
  assert.equal(openingText("Fix this", "@Bass "), "Fix this @Bass ");
  assert.equal(openingText("Fix @Bass now", "@Bass "), "Fix @Bass now");
});

test("a pinch keeps the bar between the fingers in place", () => {
  const old = laneWidth(300, 100, 1),
    wide = laneWidth(300, 100, 2);
  assert.deepEqual([old, wide], [1800, 3600]);
  const scroll = anchorScroll(120, old, wide, 500);
  assert.equal((scroll + 120) / wide, (500 + 120) / old);
  // The fingers also slid 40 points to the right.
  assert.equal(anchorScroll(120, old, wide, 500, 160), scroll - 40);
  assert.equal(anchorScroll(10, wide, old, 0), 0);
  assert.equal(anchorScroll(290, old, wide, 1500, 290, 300), 3290);
  assert.equal(anchorScroll(290, wide, old, 3300, 290, 300), 1500);
  assert.ok(headInView(100, 0, 300) && !headInView(301, 0, 300));
});

test("1,000 songs keep duplicate names distinct and sort without changing the host list", () => {
  const songs = Array.from({ length: 1000 }, (_, i) => ({
    id: String(i),
    name: i % 2 ? "Light" : "After",
    updatedAt: i,
  }));
  assert.equal(library(songs, "", false)[0].id, "999");
  assert.equal(library(songs, "", true)[0].name, "After");
  assert.equal(library(songs, " LIGHT ", false).length, 500);
  assert.equal(songs[0].id, "0");
  assert.deepEqual(library(songs, "unknown", true), []);
});
test("archive follows open threads and old hosts search previews", () => {
  const rows = [
    { title: "Closed", archived: true, pinned: true },
    { title: "Older", preview: "Vocal", pinned: true },
    { title: "Newest", updatedAt: 20 },
  ];
  assert.deepEqual(
    threadResults(rows, "").map((r) => r.title),
    ["Older", "Newest", "Closed"],
  );
  assert.equal(threadResults(rows, " VOCAL ")[0].title, "Older");
});
test("scroll windows include both visible edges with bounded overscan", () => {
  for (const width of [121, 286, 380])
    for (let x = 0; x < 14000; x += 29) {
      const [a, b] = visibleRange(x, width);
      assert.ok(a >= 0 && a <= x && b >= x + width && b - a <= width * 2.5);
    }
});
test("unchanged responses preserve references and changed revisions replace the cache", () => {
  const song = { id: "a", revision: "1" };
  assert.equal(refreshedSong(song, { unchanged: true }), song);
  assert.equal(refreshedSong(song, { song: { ...song } }), song);
  const next = { ...song, revision: "2" };
  assert.equal(refreshedSong(song, { song: next }), next);
  assert.throws(() => refreshedSong(undefined, { unchanged: true }));
});
test("MIDI conflicts distinguish mix changes from replaced clips", () => {
  const song = {
    revision: "one",
    tracks: [{ name: "Keys", clips: [{ notes: [60] }] }],
  };
  const now = {
    revision: "two",
    tracks: [{ ...song.tracks[0], volumeDb: -6 }],
  };
  assert.equal(clipChanged(song, now, 0, 0), false);
  now.tracks[0].clips = [{ notes: [62] }];
  assert.equal(clipChanged(song, now, 0, 0), true);
  assert.equal(clipChanged(song, { revision: "two", tracks: [] }, 0, 0), true);
  assert.equal(clipChanged(song, now, null, null), false);
});
test("change counts read naturally and retain unknown parts", () => {
  assert.equal(
    changeSummary("Tracks 0 → 1 · Clips 4 · Notes 5 → 12 · Changed 2 cues"),
    "1 new track · 4 clips · Notes 5 → 12 · 2 cues",
  );
});

test("quick playback starts at the cursor and never asks past the end", () => {
  assert.deepEqual(passage(31.75, 180), { from: 31.75, to: 51.75 });
  assert.deepEqual(passage(177, 180), { from: 177, to: 180 });
  assert.deepEqual(passage(180, 180), { from: 0, to: 20 });
  assert.deepEqual(passage(0, 8), { from: 0, to: 8 });
});

test("effect steps stay in range without fractional drift", () => {
  assert.equal(effectAmount(0.98, 1), 1);
  assert.equal(effectAmount(0.03, -1), 0);
  assert.equal(effectAmount(0.1, 1), 0.15);
});
test("usage counts cached input once", () => {
  assert.deepEqual(usageTotals([]), { turns: 0, tokens: 0 });
  assert.deepEqual(
    usageTotals([
      { turns: 2, input: 80, cached: 60, output: 20 },
      { turns: 1, input: 10, output: 3 },
    ]),
    { turns: 3, tokens: 113 },
  );
});

test("two taps on a rack step cancel each other without shifting adjacent notes", () => {
  const hits = Array(16).fill(false);
  hits[5] = true;
  const row = { track: 0, pitch: 36, name: "Kick", hits };
  const tap = (edits, step) => toggleStep(edits, row, "Drums", step);
  const steps = (edits, names = ["Drums"]) =>
    rackChanges(edits, [row], names, 2).map((e) => e.steps);
  const draft = tap(tap({}, 5), 10);
  assert.deepEqual(steps(draft), [[5, 10]]);
  assert.deepEqual(steps(tap(tap(draft, 0), 0)), [[5, 10]]);
  assert.deepEqual(steps(tap(draft, 5)), [[10]]);
  // The track at this place is a different one now.
  assert.deepEqual(steps(draft, ["Bass"]), []);
  // Once saved, nothing is left to send.
  const [edit] = rackChanges(draft, [row], ["Drums"], 2);
  const saved = applied([row], edit);
  assert.equal(saved[0].hits[5], false);
  assert.equal(saved[0].hits[10], true);
  assert.deepEqual(rackChanges(draft, saved, ["Drums"], 2), []);
});

test("speech distinguishes the model download from listening and a zero percent start", () => {
  assert.equal(speechProgress("preparing"), "Preparing audio…");
  assert.equal(
    speechProgress("downloading", 0),
    "Downloading speech model · 0%",
  );
  assert.equal(speechProgress("listening", 0.512), "Transcribing · 51%");
  assert.equal(speechProgress("listening", 1.001), "Transcribing · 100%");
});

test("a newer host can enrich an unchanged cached song with mixer inserts", () => {
  const cached = { id: "one", revision: "1", tracks: [{}] };
  const song = {
    ...cached,
    tracks: [{ effects: [{ name: "Space", amount: 0.2 }] }],
  };
  assert.equal(refreshedSong(cached, { song }), song);
});
