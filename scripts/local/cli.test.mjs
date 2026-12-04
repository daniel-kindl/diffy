// Run the project scripts as CI runs them, and check that stderr and stdout
// contain no text from the body or the event file.
import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const SCRIPTS = resolve(import.meta.dirname);
const MARKER = "zzsecretmarker";

function run(script, event) {
  const dir = mkdtempSync(join(tmpdir(), "cli-"));
  const path = join(dir, "event.json");
  writeFileSync(path, typeof event === "string" ? event : JSON.stringify(event));
  const env = { ...process.env, GITHUB_EVENT_PATH: path };
  return spawnSync(process.execPath, [join(SCRIPTS, script)], { cwd: SCRIPTS, env, encoding: "utf8" });
}

function assertNoMarker(result) {
  assert.ok(!result.stdout.includes(MARKER), "stdout has text from the input");
  assert.ok(!result.stderr.includes(MARKER), "stderr has text from the input");
}

test("a malformed event file is not in the output", () => {
  const result = run("check-pr-body.mjs", `{"pull_request": {"body": "${MARKER}`);
  assert.equal(result.status, 2);
  assert.match(result.stderr, /not valid JSON/);
  assertNoMarker(result);
});

test("an invalid PR body is not in the output", () => {
  const result = run("check-pr-body.mjs", { pull_request: { body: `${MARKER} Closes`, user: { login: MARKER } } });
  assert.equal(result.status, 1);
  assertNoMarker(result);
});

test("a pull request from a bot skips the body check", () => {
  const result = run("check-pr-body.mjs", { pull_request: { body: "", user: { login: "renovate[bot]" } } });
  assert.equal(result.status, 0);
  assert.match(result.stdout, /bot opened this pull request/);
});

test("a pull request from a person with an empty body fails", () => {
  const result = run("check-pr-body.mjs", { pull_request: { body: "", user: { login: "someone" } } });
  assert.equal(result.status, 1);
  assert.match(result.stderr, /must link an issue/);
});
