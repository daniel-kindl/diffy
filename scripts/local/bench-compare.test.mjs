import { test } from "node:test";
import assert from "node:assert/strict";
import { compare, markdown, parseRun } from "./bench-compare.mjs";

function line(name, median) {
  return JSON.stringify({ case: name, hunks: 1, canonical_ms_median: median, anchor_map_ms: 1 });
}

test("a run is one JSON line for each case, and other lines are skipped", () => {
  const run = parseRun(
    ["   Compiling diffy", line("a", 10), "", "Running benches", line("b", 2.5)].join("\n"),
  );
  assert.deepEqual([...run.entries()], [
    ["a", 10],
    ["b", 2.5],
  ]);
});

test("the best median of the runs of each side is compared", () => {
  const rows = compare(
    [parseRun(line("a", 100)), parseRun(line("a", 90))],
    [parseRun(line("a", 120)), parseRun(line("a", 99))],
  );
  assert.deepEqual(rows, [
    { name: "a", base: 90, head: 99, change: 0.1, status: "ok" },
  ]);
});

test("a case more than 25 percent and 2 ms slower is a regression", () => {
  const [row] = compare([parseRun(line("a", 100))], [parseRun(line("a", 126))]);
  assert.equal(row.status, "regression");
  const [ok] = compare([parseRun(line("a", 100))], [parseRun(line("a", 125))]);
  assert.equal(ok.status, "ok");
});

test("a small case is not a regression for less than 2 ms", () => {
  const [row] = compare([parseRun(line("a", 2))], [parseRun(line("a", 3.9))]);
  assert.equal(row.status, "ok");
  const [slow] = compare([parseRun(line("a", 2))], [parseRun(line("a", 4.1))]);
  assert.equal(slow.status, "regression");
});

test("a faster case is ok", () => {
  const [row] = compare([parseRun(line("a", 100))], [parseRun(line("a", 50))]);
  assert.equal(row.status, "ok");
  assert.equal(row.change, -0.5);
});

test("a case that the head lost is a failure, and a new case is not", () => {
  const rows = compare([parseRun(line("a", 1))], [parseRun(line("b", 1))]);
  assert.deepEqual(rows, [
    { name: "a", base: 1, head: null, change: null, status: "missing" },
    { name: "b", base: null, head: 1, change: null, status: "new" },
  ]);
});

test("a side with no case at all is an error", () => {
  assert.throws(() => compare([parseRun("no json")], [parseRun(line("a", 1))]), /no benchmark/);
  assert.throws(() => compare([parseRun(line("a", 1))], []), /no benchmark/);
});

test("the summary is a Markdown table with the outcome", () => {
  const rows = compare([parseRun(line("a", 100))], [parseRun(line("a", 130))]);
  assert.equal(
    markdown(rows),
    [
      "| Case | Base (ms) | Head (ms) | Change | Status |",
      "| --- | --- | --- | --- | --- |",
      "| a | 100.0 | 130.0 | +30.0% | regression |",
      "",
      "1 case is more than 25 percent and 2 ms slower than the base. The runner is shared, so check a regression on the reference host (Q38).",
      "",
    ].join("\n"),
  );
  const ok = compare([parseRun(line("a", 100))], [parseRun(line("a", 100))]);
  assert.match(markdown(ok), /No case is more than 25 percent and 2 ms slower/);
  assert.match(markdown(ok), /\| a \| 100\.0 \| 100\.0 \| \+0\.0% \| ok \|/);
});
