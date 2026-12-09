#!/usr/bin/env node
// Compare the canonical benchmark of a pull request with its base (F-07, #116).
// CI runs both on the same runner, so only the relative change counts (Q38,
// Q56). Each side runs more than once, and the best median of each case is
// compared, which takes out a part of the noise of a shared runner.
//
//   node scripts/local/bench-compare.mjs --base a.jsonl b.jsonl --head c.jsonl d.jsonl
//
// It prints a Markdown table. It exits with 1 when a case is a regression or
// the head lost a case.

import { readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

/** A case is a regression when it is slower by more than both limits. */
export const LIMIT_RATIO = 0.25;
export const LIMIT_MS = 2;

/** The median of each case of one run (`cargo bench --bench canonical`). */
export function parseRun(text) {
  const run = new Map();
  for (const raw of text.split("\n")) {
    const l = raw.trim();
    if (!l.startsWith("{")) continue;
    let v;
    try {
      v = JSON.parse(l);
    } catch {
      continue;
    }
    if (typeof v.case === "string" && typeof v.canonical_ms_median === "number") {
      run.set(v.case, v.canonical_ms_median);
    }
  }
  return run;
}

function best(runs) {
  const out = new Map();
  for (const run of runs) {
    for (const [name, ms] of run) {
      out.set(name, Math.min(ms, out.get(name) ?? Infinity));
    }
  }
  return out;
}

const round = (x) => Math.round(x * 1000) / 1000;

/** One row for each case of either side, in the order of the base. */
export function compare(baseRuns, headRuns) {
  const base = best(baseRuns);
  const head = best(headRuns);
  if (base.size === 0 || head.size === 0) {
    throw new Error("a side has no benchmark case: did the benchmark run?");
  }
  const rows = [];
  for (const [name, b] of base) {
    const h = head.get(name);
    if (h === undefined) {
      rows.push({ name, base: b, head: null, change: null, status: "missing" });
      continue;
    }
    const slower = h - b > LIMIT_MS && h > b * (1 + LIMIT_RATIO);
    rows.push({ name, base: b, head: h, change: round((h - b) / b), status: slower ? "regression" : "ok" });
  }
  for (const [name, h] of head) {
    if (!base.has(name)) rows.push({ name, base: null, head: h, change: null, status: "new" });
  }
  return rows;
}

const ms = (x) => (x === null ? "-" : x.toFixed(1));
const pct = (x) => (x === null ? "-" : `${x >= 0 ? "+" : ""}${(x * 100).toFixed(1)}%`);

/** The job summary. */
export function markdown(rows) {
  const out = ["| Case | Base (ms) | Head (ms) | Change | Status |", "| --- | --- | --- | --- | --- |"];
  for (const r of rows) {
    out.push(`| ${r.name} | ${ms(r.base)} | ${ms(r.head)} | ${pct(r.change)} | ${r.status} |`);
  }
  out.push("");
  const slow = rows.filter((r) => r.status === "regression").length;
  const lost = rows.filter((r) => r.status === "missing").length;
  if (slow > 0) {
    out.push(
      `${slow} ${slow === 1 ? "case is" : "cases are"} more than 25 percent and 2 ms slower than the base. The runner is shared, so check a regression on the reference host (Q38).`,
    );
  } else {
    out.push("No case is more than 25 percent and 2 ms slower than the base.");
  }
  if (lost > 0) out.push(`The head has no result for ${lost} ${lost === 1 ? "case" : "cases"} of the base.`);
  out.push("");
  return out.join("\n");
}

function main(args) {
  const b = args.indexOf("--base");
  const h = args.indexOf("--head");
  if (b !== 0 || h < 2 || h === args.length - 1) {
    throw new Error("usage: bench-compare.mjs --base <run>... --head <run>...");
  }
  const read = (files) => files.map((f) => parseRun(readFileSync(f, "utf8")));
  const rows = compare(read(args.slice(1, h)), read(args.slice(h + 1)));
  process.stdout.write(markdown(rows));
  return rows.some((r) => r.status === "regression" || r.status === "missing") ? 1 : 0;
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  try {
    process.exitCode = main(process.argv.slice(2));
  } catch (e) {
    console.error(`bench-compare: ${e.message}`);
    process.exitCode = 1;
  }
}
