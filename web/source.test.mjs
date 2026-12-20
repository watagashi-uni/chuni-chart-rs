// SPDX-License-Identifier: AGPL-3.0-only
// node --test web/source.test.mjs
import test from "node:test";
import assert from "node:assert/strict";
import { chartURL, details, getText, maxBytes } from "./static/source.mjs";

test("GitHub file links become raw links, including refs and escaped names", () => {
  for (const kind of ["blob", "raw"]) {
    const source = "https://github.com/owner/project/" + kind + "/refs/heads/main/a%20b.c2s?raw=1#L1";
    assert.equal(chartURL(source).href, "https://raw.githubusercontent.com/owner/project/refs/heads/main/a%20b.c2s");
  }
  const plain = "https://example.org/other.c2s?revision=12&name=%23";
  assert.equal(chartURL(plain + "#L3").href, plain);
});

test("invalid input and credential-bearing URLs are rejected", () => {
  for (const input of ["wrong", "file:///x", "javascript:void(0)", "http://example.org/chart", "https://github.com/owner/project", "https://user@example.org/"]) {
    assert.throws(() => chartURL(input));
  }
});

test("file input is bounded even before Rust is loaded", async () => {
  assert.equal(await getText(new Blob(["BPM_DEF 123.4"])), "BPM_DEF 123.4");
  await assert.rejects(getText(new Blob([new Uint8Array(maxBytes + 1)])), /20 MiB/);
  assert.deepEqual(details("BPM_DEF 160\nLEVEL\t30.0\n", "0010_append.c2s"), { diff: "APPEND", label: "APPEND  Lv. 30" });
  assert.equal(details("BPM_DEF 160", "a.c2s").label, "");
});
