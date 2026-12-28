import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { reachesRust } from "./rust-scope.mjs";

const SCRIPT = fileURLToPath(new URL("rust-scope.mjs", import.meta.url));

test("a change of the page, the docs or the scripts does not reach Rust", () => {
  assert.equal(reachesRust(["apps/desktop/ui/src/main.ts", "docs/a.html", "website/src/pages/index.astro", "README.md"]), false);
  assert.equal(reachesRust(["scripts/local/release.mjs"]), false);
});

test("one path of Rust is enough", () => {
  for (const path of [
    "crates/diffy-git/src/lib.rs",
    "Cargo.lock",
    "apps/desktop/tauri.conf.json",
    "apps/desktop/ui.rs",
    ".github/workflows/rust.yml",
    "unknown.txt",
  ])
    assert.equal(reachesRust(["README.md", path]), true, path);
});

test("each script that the Rust jobs run reaches Rust", () => {
  const workflow = readFileSync(new URL("../../.github/workflows/rust.yml", import.meta.url), "utf8");
  const scripts = new Set(workflow.match(/scripts\/local\/[\w.-]+/g));
  assert.ok(scripts.size >= 2);
  for (const path of scripts) assert.equal(reachesRust([path]), true, path);
});

test("a change that is not known runs the checks", () => {
  assert.equal(reachesRust([]), true);
});

test("the script reads the last commit, and a push always runs the checks", () => {
  const dir = mkdtempSync(join(tmpdir(), "rust-scope-"));
  try {
    const git = (...args) =>
      execFileSync("git", ["-c", "user.name=t", "-c", "user.email=t@t", ...args], { cwd: dir });
    const answer = (event) => {
      const output = join(dir, "..", `${Date.now()}-${event}.txt`);
      writeFileSync(output, "");
      const env = { ...process.env, GITHUB_EVENT_NAME: event, GITHUB_OUTPUT: output };
      execFileSync(process.execPath, [SCRIPT], { cwd: dir, env });
      const text = readFileSync(output, "utf8");
      rmSync(output);
      return text;
    };
    git("init", "-q");
    mkdirSync(join(dir, "crates"));
    writeFileSync(join(dir, "crates/a.rs"), "fn a() {}\n");
    git("add", ".");
    git("commit", "-qm", "one");
    writeFileSync(join(dir, "README.md"), "text\n");
    git("add", ".");
    git("commit", "-qm", "two");
    assert.equal(answer("pull_request"), "rust=false\n");
    assert.equal(answer("push"), "rust=true\n");
    // A file that moves out of Rust changes Rust.
    renameSync(join(dir, "crates/a.rs"), join(dir, "a.md"));
    git("add", "-A");
    git("commit", "-qm", "three");
    assert.equal(answer("pull_request"), "rust=true\n");
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
