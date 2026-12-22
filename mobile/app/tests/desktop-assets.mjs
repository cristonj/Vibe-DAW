import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { glyphs } from "../src/glyphs.ts";
import score from "../src/score/osmdHtml.ts";

const desktop = path => readFileSync(new URL("../../../src/" + path, import.meta.url), "utf8");

test("every desktop icon has a drawable mobile vector", () => {
  const source = desktop("skin/icons/glyphs.rs");
  const names = source.match(/pub enum Glyph \{([^}]+)\}/)[1].match(/\w+/g);
  assert.deepEqual(Object.keys(glyphs), names);
  for (const [name, paths] of Object.entries(glyphs)) {
    assert.ok(paths.length, name);
    for (const path of paths) {
      assert.match(path.d, /^[Mm]/, name);
      assert.doesNotMatch(path.d, /NaN|undefined|Infinity/, name);
    }
  }
});

test("the offline score includes the desktop notation license", () => {
  assert.ok(score.includes(desktop("studio/score/OFL.txt").replaceAll("\r", "")));
  assert.ok(!score.includes("<script src="));
});
