import test from "node:test";
import assert from "node:assert/strict";
import {
  clockLabel,
  noteLabel,
  stepLabel,
  trackLabel,
} from "../src/spoken.ts";

test("VoiceOver hears what a shape means", () => {
  assert.equal(stepLabel("Kick", 4, true), "Kick, step 5, on");
  assert.equal(noteLabel("E♭4", "2.1", 1), "E♭4, bar 2.1, 1 beat");
  assert.equal(noteLabel("Kick", "2.1", 0.25), "Kick, bar 2.1, 0.25 beats");
  assert.equal(trackLabel("Bass", 1), "Select Bass, 1 clip");
  assert.equal(clockLabel(65.9), "1 min 5 sec");
});
