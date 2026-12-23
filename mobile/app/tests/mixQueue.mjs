import test from "node:test";
import assert from "node:assert/strict";
import { SongChanged, editQueue, overlay } from "../src/mixQueue.ts";

const track = (name) => ({
  name,
  volumeDb: 0,
  pan: 0,
  muted: false,
  solo: false,
  clips: [],
});
const base = {
  id: "song",
  revision: "r0",
  tracks: [track("Drums"), track("Bass")],
};
function studio({ song = base, gate, reject, latest } = {}) {
  let host = song,
    number = 0;
  const sent = [],
    errors = [],
    shown = { song, pending: new Map(), confirmed: [] };
  const queue = editQueue({
    delay: 5,
    async send(revision, edit) {
      sent.push({ revision, ...edit });
      await gate?.(sent.length);
      if (reject) throw reject(sent.length);
      if (revision !== host.revision) throw new SongChanged("The song changed.");
      const tracks = host.tracks.slice();
      if (edit.kind === "mix") {
        const { kind, track, ...values } = edit;
        tracks[track] = { ...tracks[track], ...values };
      }
      return (host = { ...host, revision: "r" + ++number, tracks });
    },
    open: async () => (host = latest ?? host),
    confirmed(next) {
      shown.confirmed.push(next.revision);
      shown.song = next;
    },
    moved: (pending) => (shown.pending = pending),
    failed: (error) => errors.push(error.message),
  });
  queue.accept(song);
  return {
    queue,
    sent,
    errors,
    shown,
    host: () => host,
    change: (next) => (host = next),
    view: () => overlay(shown.song, shown.pending),
  };
}
function gated() {
  let open;
  const wait = new Promise((resolve) => (open = resolve));
  return { open, gate: () => wait };
}

test("mute then solo while a change is saving keeps both", async () => {
  const { open, gate } = gated();
  const s = studio({ gate });
  s.queue.mix(0, { muted: true });
  const first = s.queue.flush();
  await Promise.resolve();
  s.queue.mix(0, { solo: true });
  assert.equal(s.view().tracks[0].muted, true);
  assert.equal(s.view().tracks[0].solo, true);
  open();
  await first;
  assert.equal(s.view().tracks[0].solo, true);
  await s.queue.flush();
  const { muted, solo } = s.host().tracks[0];
  assert.deepEqual([muted, solo], [true, true]);
  assert.deepEqual(
    s.sent.map((e) => e.revision),
    ["r0", "r1"],
  );
  assert.equal(s.shown.pending.size, 0);
});
test("a quick run of fader moves sends the last one", async () => {
  const s = studio();
  for (const volumeDb of [-1, -2, -3, -4, -5]) s.queue.mix(1, { volumeDb });
  await s.queue.flush();
  assert.deepEqual(
    s.sent.map((e) => e.volumeDb),
    [-5],
  );
});
test("two tracks make one confirmed revision", async () => {
  const s = studio();
  s.queue.mix(0, { muted: true });
  s.queue.mix(1, { muted: true });
  await s.queue.flush();
  assert.equal(s.sent.length, 2);
  assert.deepEqual(s.shown.confirmed, ["r2"]);
  assert.equal(s.shown.song.tracks[0], s.host().tracks[0]);
});
test("a failed change goes back to the confirmed value", async () => {
  const s = studio({ reject: () => Error("Offline") });
  s.queue.mix(0, { volumeDb: -9 });
  s.queue.mix(1, { muted: true });
  assert.equal(s.view().tracks[0].volumeDb, -9);
  await s.queue.flush();
  assert.equal(s.view().tracks[0].volumeDb, 0);
  assert.equal(s.view().tracks[1].muted, false);
  assert.deepEqual(s.errors, ["Offline"]);
  assert.equal(s.sent.length, 1);
});
test("a change made elsewhere is kept, and the move is tried once more", async () => {
  const s = studio();
  s.change({
    ...base,
    revision: "x",
    tracks: [{ ...track("Drums"), pan: 0.5 }, track("Bass")],
  });
  s.queue.mix(0, { muted: true });
  await s.queue.flush();
  const { pan, muted } = s.host().tracks[0];
  assert.deepEqual([pan, muted], [0.5, true]);
  assert.deepEqual(s.errors, []);
});
test("a move for a track that is gone is dropped with a message", async () => {
  const s = studio();
  s.change({ ...base, revision: "x", tracks: [track("Bass"), track("Drums")] });
  s.queue.mix(0, { muted: true });
  await s.queue.flush();
  assert.equal(s.errors.length, 1);
  assert.equal(s.shown.pending.size, 0);
  assert.ok(s.host().tracks.every((t) => !t.muted));
});
test("a song that keeps changing is not retried forever", async () => {
  const s = studio({ reject: () => new SongChanged("The song changed.") });
  s.queue.mix(0, { muted: true });
  await s.queue.flush();
  assert.equal(s.sent.length, 2);
  assert.equal(s.shown.pending.size, 0);
  assert.equal(s.errors.length, 1);
});
test("other edits wait for the mixer and use its new revision", async () => {
  const s = studio();
  s.queue.mix(0, { muted: true });
  await s.queue.run({ kind: "lyrics", lines: [] });
  assert.deepEqual(
    s.sent.map((e) => [e.kind, e.revision]),
    [
      ["mix", "r0"],
      ["lyrics", "r1"],
    ],
  );
});
test("a drafted edit is refused when another device changed the song first", async () => {
  const s = studio();
  s.change({ ...base, revision: "x" });
  s.queue.mix(0, { muted: true });
  await assert.rejects(s.queue.run({ kind: "lyrics", lines: [] }), SongChanged);
  assert.ok(s.sent.every((e) => e.kind === "mix"));
  // The next edit is made against the refreshed song.
  await s.queue.run({ kind: "lyrics", lines: [] });
});
