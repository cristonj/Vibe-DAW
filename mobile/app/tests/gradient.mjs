import assert from "node:assert/strict";
import { test } from "node:test";
import { lineRamp } from "../src/lyrics/gradient.ts";

test("adjacent lyric pieces meet at the same color throughout the animation", () => {
  for (const palette of [0, 1, 2]) {
    for (const seconds of [0, 2, 5.5, 11, 14, 22]) {
      const ramp = lineRamp(palette, seconds);
      const left = ramp(0, 0.23),
        right = ramp(0.23, 1);
      assert.equal(left.at(-1).color, right[0].color);
      for (const stops of [left, right]) {
        assert.equal(stops[0].offset, 0);
        assert.equal(stops.at(-1).offset, 1);
        assert.ok(stops.every((s) => /^#[\da-f]{6}$/.test(s.color)));
      }
    }
  }
});

test("a stationary lyric spans one desktop ramp from violet to amber", () => {
  const ramp = lineRamp(0, 0);
  assert.equal(ramp(0, 1).length, 3);
  assert.notEqual(ramp(0, 0.5)[0].color, ramp(0.5, 1)[0].color);
  assert.deepEqual(
    lineRamp(2, 0)(0, 1).map((s) => s.color),
    Array(3).fill("#f6f8ff"),
  );
});
