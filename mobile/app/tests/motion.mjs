import { test } from "node:test";
import assert from "node:assert/strict";
import { musicalPosition, downbeat, dotPulse } from "../src/motion.ts";
test("tempo ramps, meter changes and loop resets use the project clock", () => {
  const song = {
    meter: [4, 4],
    bpm: 60,
    tempo: [
      { beat: 0, bpm: 60, second: 0 },
      { beat: 4, bpm: 120, second: 4 * Math.log(2), ramp: true },
    ],
    meters: [{ bar: 2, start: 4, numerator: 6, denominator: 8 }],
  };
  assert.ok(Math.abs(musicalPosition(song, 4 * Math.log(1.5)).beat - 2) < 1e-9);
  const m = musicalPosition(song, 4 * Math.log(2) + 1.75);
  assert.equal(m.bar, 3);
  assert.equal(m.unit, 2);
  assert.ok(Math.abs(m.since - 0.5) < 1e-9);
  assert.equal(musicalPosition(song, 0).bar, 1);
});
test("silent tracks stay still and the downbeat rolls across the four letters", () => {
  assert.equal(downbeat(0.32, 0, 0), 0);
  assert.ok(downbeat(0.32, 0.7, 0) > downbeat(0.32, 0.2, 0));
  assert.ok(downbeat(0.16, 1, 0) > downbeat(0.16, 1, 2));
  for (let i = 0; i < 4; i++)
    for (let n = 0; n < 500; n++) {
      const y = downbeat(n * 0.01, 1, i);
      assert.ok(y >= 0 && y <= 1.46);
      if (n > 100) assert.equal(y, 0);
    }
  assert.equal(dotPulse(0.5, 0), 1);
  assert.equal(dotPulse(2, 1), 1.21);
});
