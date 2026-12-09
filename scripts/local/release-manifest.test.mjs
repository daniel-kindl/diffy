import { after, test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { channelOf, manifest, publicKeyFile, signedVersion } from "./release-manifest.mjs";

// A signature in the shape of `tauri build`: the base64 text of a minisign
// signature file. Only the trusted comment matters here.
function sig(trusted) {
  const text = [
    "untrusted comment: signature from tauri secret key",
    "RUSGeneratedSignatureBytes==",
    `trusted comment: ${trusted}`,
    "GlobalSignatureBytes==",
    "",
  ].join("\n");
  return Buffer.from(text).toString("base64");
}

const dirs = [];
function tempDir(prefix) {
  const dir = mkdtempSync(join(tmpdir(), prefix));
  dirs.push(dir);
  return dir;
}
after(() => {
  for (const dir of dirs) rmSync(dir, { recursive: true, force: true });
});

const SIG = sig("timestamp:1765263000\tfile:Diffy_0.0.1_amd64.AppImage\tversion:0.0.1");

test("a v0.0.x version or a pre-release part is a pre-release (Q36)", () => {
  for (const v of ["0.0.1", "0.0.12", "0.1.0-rc.1", "1.0.0-beta.2"]) {
    assert.equal(channelOf(v), "prerelease", v);
  }
});

test("each other version is stable", () => {
  for (const v of ["0.1.0", "0.2.3", "1.0.0", "10.20.30"]) {
    assert.equal(channelOf(v), "stable", v);
  }
});

test("0.0.0 and anything that is not a version are refused", () => {
  for (const v of [
    "0.0.0",
    "",
    "v0.0.1",
    "0.0",
    "0.0.1 ",
    "01.0.0",
    "0.0.1+build",
    "0.0.1-",
    "0.0.1;rm -rf /",
    "0.0.1\n0.0.2",
    undefined,
  ]) {
    assert.throws(() => channelOf(v), /version/, String(v));
  }
});

test("the signed version is read from the trusted comment", () => {
  assert.equal(signedVersion(SIG), "0.0.1");
  assert.equal(signedVersion(sig("timestamp:1\tfile:x")), null);
  assert.equal(signedVersion(Buffer.from("no comment").toString("base64")), null);
});

test("the manifest has the AppImage of this version and its signature", () => {
  const m = manifest({
    version: "0.0.1",
    signature: SIG,
    url: "https://github.com/daniel-kindl/diffy/releases/download/v0.0.1/Diffy_0.0.1_amd64.AppImage",
    pubDate: "2026-12-09T10:00:00.000Z",
  });
  assert.deepEqual(m, {
    version: "0.0.1",
    pub_date: "2026-12-09T10:00:00.000Z",
    platforms: {
      "linux-x86_64-appimage": {
        signature: SIG,
        url: "https://github.com/daniel-kindl/diffy/releases/download/v0.0.1/Diffy_0.0.1_amd64.AppImage",
      },
    },
  });
});

test("a signature of another version or with no version is refused (Q73)", () => {
  const base = { version: "0.0.2", url: "https://example.invalid/a", pubDate: "x" };
  assert.throws(() => manifest({ ...base, signature: SIG }), /0\.0\.1/);
  assert.throws(() => manifest({ ...base, signature: sig("timestamp:1") }), /no version/);
});

test("the public key file comes from the updater config of the app", () => {
  const dir = tempDir("diffy-key-");
  const keyText = "untrusted comment: minisign public key: ABCD\nRWQabc==\n";
  const key = Buffer.from(keyText).toString("base64");
  const conf = join(dir, "tauri.conf.json");
  writeFileSync(conf, JSON.stringify({ plugins: { updater: { pubkey: key } } }));
  assert.equal(publicKeyFile(conf), keyText);
});

test("an empty or a wrong key stops the release (Q52)", () => {
  const dir = tempDir("diffy-key-");
  const conf = join(dir, "tauri.conf.json");
  for (const config of [{ plugins: { updater: { pubkey: "" } } }, { plugins: {} }, {}]) {
    writeFileSync(conf, JSON.stringify(config));
    assert.throws(() => publicKeyFile(conf), /no public key/);
  }
  const hello = Buffer.from("hello").toString("base64");
  writeFileSync(conf, JSON.stringify({ plugins: { updater: { pubkey: hello } } }));
  assert.throws(() => publicKeyFile(conf), /minisign public key/);
});

test("the commands that the release workflow runs", () => {
  const script = fileURLToPath(new URL("./release-manifest.mjs", import.meta.url));
  const run = (...args) => spawnSync(process.execPath, [script, ...args], { encoding: "utf8" });
  const dir = tempDir("diffy-cli-");

  const channel = run("channel", "0.0.1");
  assert.equal(channel.status, 0, channel.stderr);
  assert.equal(channel.stdout, "prerelease\n");
  assert.equal(run("channel", "0.0.0").status, 1);

  const keyText = "untrusted comment: minisign public key: ABCD\nRWQabc==\n";
  const conf = join(dir, "tauri.conf.json");
  writeFileSync(conf, JSON.stringify({ plugins: { updater: { pubkey: Buffer.from(keyText).toString("base64") } } }));
  const key = run("public-key", conf);
  assert.equal(key.status, 0, key.stderr);
  assert.equal(key.stdout, keyText);

  const appimage = join(dir, "Diffy_0.0.1_amd64.AppImage");
  writeFileSync(appimage, "app");
  writeFileSync(`${appimage}.sig`, SIG);
  const base = "https://github.com/daniel-kindl/diffy/releases/download/v0.0.1";
  const out = run("manifest", "0.0.1", appimage, base);
  assert.equal(out.status, 0, out.stderr);
  const m = JSON.parse(out.stdout);
  assert.equal(m.version, "0.0.1");
  assert.equal(m.platforms["linux-x86_64-appimage"].url, `${base}/Diffy_0.0.1_amd64.AppImage`);
  assert.equal(m.platforms["linux-x86_64-appimage"].signature, SIG);

  assert.equal(run("manifest", "0.0.2", appimage, base).status, 1, "signature of another version");
  assert.equal(run("nothing").status, 1, "usage");
});
