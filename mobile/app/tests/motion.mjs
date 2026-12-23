import { test } from "node:test";
import assert from "node:assert/strict";
import {
  timeline,
  beatTime,
  musicalPosition,
  downbeat,
  dotPulse,
} from "../src/motion.ts";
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
  const ruler = timeline({ ...song, duration: 8 }, 800);
  assert.ok(Math.abs(ruler.bars[2].x - 100 * (4 * Math.log(2) + 1.5)) < 1e-8);
  assert.equal(ruler.bars[2].number, 3);
  assert.ok(Math.abs(beatTime(song, 2) - 4 * Math.log(1.5)) < 1e-9);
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

test("ruler and seek agree at zoom levels and song boundaries", () => {
  for (const width of [240, 800]) {
    const ruler = timeline({ duration: 20, bpm: 96, meter: [4, 4] }, width);
    assert.equal(ruler.seconds(ruler.x(7.5)), 7.5);
    assert.equal(ruler.seconds(-10), 0);
    assert.equal(ruler.seconds(width + 10), 20);
    assert.equal(musicalPosition({ bpm: 96, meter: [4, 4] }, 10).bar, 5);
    assert.equal(ruler.bars[1].x, width / 8);
  }
  const at = musicalPosition({ bpm: 120, meter: [6, 8] }, 1.75);
  assert.deepEqual([at.bar, at.unit], [2, 2]);
});
