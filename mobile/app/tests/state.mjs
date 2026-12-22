import test from "node:test";
import assert from "node:assert/strict";
import { dismisses, friendly, poll, position, timeline } from "../src/state.ts";
test("ruler and seek agree at zoom levels and song boundaries", () => {
  for (const width of [240, 800]) {
    const ruler = timeline(20, width, 96, [4, 4]);
    assert.equal(ruler.seconds(ruler.x(7.5)), 7.5);
    assert.equal(ruler.seconds(-10), 0);
    assert.equal(ruler.seconds(width + 10), 20);
    assert.equal(ruler.location(10), "5.1");
    assert.equal(ruler.bars[1].x, width / 8);
  }
  assert.equal(timeline(9, 300, 120, [6, 8]).location(1.75), "2.2");
});
test("an outdated desktop explains how to fix it", () => {
  assert.match(
    friendly("Unsupported Connect operation"),
    /Quit and reopen Vibe/,
  );
  assert.equal(friendly("Read only."), "Read only.");
});
test("sheets close on a long pull or a flick", () => {
  assert.equal(dismisses(130, 0, 500), true);
  assert.equal(dismisses(30, 1, 500), true);
  assert.equal(dismisses(60, 0.1, 500), false);
  assert.equal(dismisses(4, 2, 500), false);
});
test("background suspends even pending work", () =>
  assert.equal(poll({ busy: true }, false), 0));
test("active polling follows producer state", () =>
  assert.deepEqual([poll({ busy: true }, true), poll({}, true)], [1000, 4000]));
const lines = [
  {
    start: 1,
    end: 3,
    words: [
      { start: 1, end: 2 },
      { start: 2, end: 2.8 },
    ],
  },
];
test("word boundaries are exclusive", () =>
  assert.deepEqual(position(lines, 2), { line: 0, word: 1 }));
test("gaps and line endings", () => {
  assert.equal(position(lines, 2.9).word, -1);
  assert.equal(position(lines, 3).line, -1);
});
import { demoCall } from "../src/demo.ts";
test("a queued edit follows the one before it, then can be stopped", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const request = (type, params = {}) =>
    demoCall({ type: "producer." + type, id: "0", ...params });
  const { thread } = await request("send", {
    thread: null,
    text: "Lower bass",
  });
  const read = async () => (await request("thread", { thread })).thread;
  await request("send", { thread, text: "Raise keys" });
  assert.deepEqual((await read()).queue, ["Raise keys"]);
  t.mock.timers.tick(5000);
  const { busy, turns } = await read();
  assert.equal(busy, true);
  assert.deepEqual(
    turns[0].parts.map((p) => p.kind),
    ["track", "edit", "notes", "audio"],
  );
  await request("stop", { thread });
  t.mock.timers.tick(5000);
  assert.equal((await read()).busy, false);
});
