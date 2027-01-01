import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash, generateKeyPairSync, sign } from "node:crypto";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import {
  buildManifest,
  compareVersions,
  parseVersion,
  readPublicKey,
  releaseNotes,
  releaseVersion,
  verifySignature,
} from "./release.mjs";

const HERE = fileURLToPath(new URL(".", import.meta.url));
const FIXTURES = join(HERE, "fixtures", "release");
const SCRIPT = join(HERE, "release.mjs");

// A signature of `tauri signer sign --app-version 0.0.1` (Tauri CLI 2.12.6), made
// with a throwaway key whose private part was deleted.
const fixture = {
  data: readFileSync(join(FIXTURES, "Diffy_0.0.1_amd64.AppImage")),
  signature: readFileSync(join(FIXTURES, "Diffy_0.0.1_amd64.AppImage.sig"), "utf8"),
  publicKey: readFileSync(join(FIXTURES, "throwaway.pub"), "utf8"),
};

const b64 = (x) => Buffer.from(x).toString("base64");

/** A minisign key pair in the text form of `tauri signer generate`. */
function keyPair(keyId = Buffer.from("0123456789abcdef", "hex")) {
  const { publicKey, privateKey } = generateKeyPairSync("ed25519");
  const raw = Buffer.from(publicKey.export({ format: "jwk" }).x, "base64url");
  const line = b64(Buffer.concat([Buffer.from("Ed"), keyId, raw]));
  const text = `untrusted comment: minisign public key: ${keyId.toString("hex").toUpperCase()}\n${line}\n`;
  return { privateKey, keyId, publicKey: b64(text) };
}

/** A signature in the form that Tauri writes: base64 of the minisign text. */
function signText(pair, data, trustedComment, { prehash = true } = {}) {
  const message = prehash ? createHash("blake2b512").update(data).digest() : data;
  const sig = sign(null, message, pair.privateKey);
  const alg = Buffer.from(prehash ? "ED" : "Ed");
  const global = sign(null, Buffer.concat([sig, Buffer.from(trustedComment)]), pair.privateKey);
  const text = [
    "untrusted comment: signature from tauri secret key",
    b64(Buffer.concat([alg, pair.keyId, sig])),
    `trusted comment: ${trustedComment}`,
    b64(global),
  ].join("\n");
  return b64(text + "\n");
}

const comment = (version, file = "Diffy_0.0.2_amd64.AppImage") =>
  `timestamp:1796832679\tfile:${file}${version === null ? "" : `\tversion:${version}`}`;

// Versions

test("a version is MAJOR.MINOR.PATCH with an optional pre-release part", () => {
  assert.deepEqual(parseVersion("1.2.3"), { major: 1, minor: 2, patch: 3, pre: [] });
  assert.deepEqual(parseVersion("0.1.0-rc.1"), { major: 0, minor: 1, patch: 0, pre: ["rc", "1"] });
  for (const bad of ["1.2", "v1.2.3", "01.2.3", "1.2.3-", "1.2.3+build", "", "1.2.3-a..b"]) {
    assert.throws(() => parseVersion(bad), /not a version/, bad);
  }
});

test("versions compare by number, and a pre-release is lower than its release", () => {
  const order = ["0.0.1", "0.0.2", "0.0.10", "0.1.0-alpha", "0.1.0-alpha.1", "0.1.0-alpha.beta", "0.1.0-rc.2", "0.1.0-rc.10", "0.1.0", "1.0.0"];
  for (let i = 0; i + 1 < order.length; i++) {
    assert.equal(compareVersions(order[i], order[i + 1]), -1, `${order[i]} < ${order[i + 1]}`);
    assert.equal(compareVersions(order[i + 1], order[i]), 1, `${order[i + 1]} > ${order[i]}`);
  }
  assert.equal(compareVersions("0.1.0", "0.1.0"), 0);
});

const files = (cargo, tauri, pkg, lock = pkg) => ({
  cargoToml: `[workspace]\nmembers = []\n\n[workspace.package]\nversion = "${cargo}"\nedition = "2024"\n\n[workspace.dependencies]\nserde = { version = "1.0.0" }\n`,
  tauriConf: JSON.stringify({ productName: "Diffy", version: tauri }),
  packageJson: JSON.stringify({ name: "diffy-ui", version: pkg }),
  packageLock: JSON.stringify({ name: "diffy-ui", version: lock, packages: { "": { name: "diffy-ui", version: lock } } }),
});

test("the release version is the one version of Cargo.toml, tauri.conf.json and package.json", () => {
  assert.deepEqual(releaseVersion({ ...files("0.0.2", "0.0.2", "0.0.2"), tags: ["v0.0.1", "channel-prerelease"] }), {
    version: "0.0.2",
    tag: "v0.0.2",
    prerelease: true,
  });
  assert.throws(
    () => releaseVersion({ ...files("0.0.2", "0.0.3", "0.0.2"), tags: [] }),
    /Cargo.toml has 0.0.2, tauri.conf.json has 0.0.3, package.json has 0.0.2/,
  );
  assert.throws(
    () => releaseVersion({ ...files("0.0.2", "0.0.2", "0.0.3"), tags: [] }),
    /Cargo.toml has 0.0.2, tauri.conf.json has 0.0.2, package.json has 0.0.3/,
  );
  assert.throws(
    () => releaseVersion({ ...files("0.0.2", "0.0.2", "0.0.2", "0.0.1"), tags: [] }),
    /package-lock.json has 0.0.1, not 0.0.2/,
  );
  // Each of the two versions of package-lock.json is checked on its own.
  const lock = (top, root) => JSON.stringify({ name: "diffy-ui", version: top, packages: { "": { name: "diffy-ui", version: root } } });
  const ok = files("0.0.2", "0.0.2", "0.0.2");
  assert.throws(() => releaseVersion({ ...ok, packageLock: lock("0.0.1", "0.0.2"), tags: [] }), /package-lock.json has 0.0.1, not 0.0.2/);
  assert.throws(() => releaseVersion({ ...ok, packageLock: lock("0.0.2", "0.0.1"), tags: [] }), /package-lock.json has 0.0.1, not 0.0.2/);
});

test("a v0.0.x version or a pre-release part is on the pre-release channel, as updates.rs selects it", () => {
  const channel = (v) => releaseVersion({ ...files(v, v, v), tags: [] }).prerelease;
  assert.equal(channel("0.0.7"), true);
  assert.equal(channel("0.1.0-rc.1"), true);
  assert.equal(channel("0.1.0"), false);
  assert.equal(channel("1.0.0"), false);
});

test("version 0.0.0 is a developer build and is refused, unless it is a dry run", () => {
  assert.throws(() => releaseVersion({ ...files("0.0.0", "0.0.0", "0.0.0"), tags: [] }), /0\.0\.0 is the developer version/);
  assert.equal(releaseVersion({ ...files("0.0.0", "0.0.0", "0.0.0"), tags: ["v0.0.1"], dryRun: true }).version, "0.0.0");
});

test("a dry run does not check the tags, so it passes after the version is released", () => {
  assert.equal(releaseVersion({ ...files("0.0.1", "0.0.1", "0.0.1"), tags: ["v0.0.1"], dryRun: true }).tag, "v0.0.1");
  assert.throws(
    () => releaseVersion({ ...files("0.0.1", "0.0.2", "0.0.1"), tags: [], dryRun: true }),
    /the versions differ/,
    "the files must still agree",
  );
});

test("a version that has a tag, or is not higher than each released version, is refused", () => {
  assert.throws(() => releaseVersion({ ...files("0.0.2", "0.0.2", "0.0.2"), tags: ["v0.0.2"] }), /tag v0\.0\.2 exists/);
  assert.throws(
    () => releaseVersion({ ...files("0.0.2", "0.0.2", "0.0.2"), tags: ["v0.0.1", "v0.0.3"] }),
    /0\.0\.2 is not higher than v0\.0\.3/,
  );
  assert.equal(releaseVersion({ ...files("0.0.2", "0.0.2", "0.0.2"), tags: ["v0.0.1", "channel-prerelease", "vnext"] }).tag, "v0.0.2");
});

// Signatures

test("the public key is the minisign key in the text of tauri signer generate", () => {
  const key = readPublicKey(fixture.publicKey);
  assert.equal(key.keyId.length, 8);
  assert.equal(key.key.length, 32);
  assert.throws(() => readPublicKey(""), /public key/);
  assert.throws(() => readPublicKey(b64("untrusted comment: x\nAAAA\n")), /public key/);
});

test("a signature of tauri signer sign verifies, and its trusted comment gives the file and the version", () => {
  const fields = verifySignature({ publicKey: fixture.publicKey, signature: fixture.signature, data: fixture.data });
  assert.equal(fields.file, "Diffy_0.0.1_amd64.AppImage");
  assert.equal(fields.version, "0.0.1");
});

test("a signature without the prehash also verifies", () => {
  const pair = keyPair();
  const data = Buffer.from("small");
  const fields = verifySignature({ publicKey: pair.publicKey, signature: signText(pair, data, comment("0.0.2"), { prehash: false }), data });
  assert.equal(fields.version, "0.0.2");
});

test("a changed file, a changed trusted comment or another key fails the verification", () => {
  const changed = Buffer.from(fixture.data);
  changed[0] ^= 1;
  assert.throws(() => verifySignature({ publicKey: fixture.publicKey, signature: fixture.signature, data: changed }), /does not match the file/);

  const text = Buffer.from(fixture.signature, "base64").toString("utf8").replace("version:0.0.1", "version:0.0.9");
  assert.throws(
    () => verifySignature({ publicKey: fixture.publicKey, signature: b64(text), data: fixture.data }),
    /trusted comment is not signed/,
  );

  const other = keyPair();
  assert.throws(() => verifySignature({ publicKey: other.publicKey, signature: fixture.signature, data: fixture.data }), /key ID/);

  // Same key ID, other key: the key ID alone does not prove the key.
  const id = readPublicKey(fixture.publicKey).keyId;
  const twin = keyPair(id);
  assert.throws(() => verifySignature({ publicKey: twin.publicKey, signature: fixture.signature, data: fixture.data }), /does not match the file/);
});

// The manifest

const linux = {
  target: "linux-x86_64",
  fileName: "Diffy_0.0.1_amd64.AppImage",
  data: fixture.data,
  signature: fixture.signature,
  url: "https://github.com/daniel-kindl/diffy/releases/download/v0.0.1/Diffy_0.0.1_amd64.AppImage",
};

test("the manifest has the version, the date, and the URL and signature of each platform", () => {
  const m = buildManifest({
    version: "0.0.1",
    publicKey: fixture.publicKey,
    notes: "Pre-release v0.0.1.",
    pubDate: new Date("2026-12-09T10:00:00Z"),
    assets: [linux],
  });
  assert.deepEqual(m, {
    version: "0.0.1",
    notes: "Pre-release v0.0.1.",
    pub_date: "2026-12-09T10:00:00.000Z",
    platforms: {
      "linux-x86_64": {
        signature: fixture.signature.trim(),
        url: "https://github.com/daniel-kindl/diffy/releases/download/v0.0.1/Diffy_0.0.1_amd64.AppImage",
      },
    },
  });
});

test("one manifest has the Linux AppImage and the Windows installer of the same release", () => {
  const pair = keyPair();
  const asset = (target, fileName) => {
    const data = Buffer.from(`the ${target} file`);
    return { target, fileName, data, signature: signText(pair, data, comment("0.0.2", fileName)), url: `https://example.invalid/${fileName}` };
  };
  const m = buildManifest({
    version: "0.0.2",
    publicKey: pair.publicKey,
    notes: "",
    pubDate: new Date(0),
    assets: [asset("linux-x86_64", "Diffy_0.0.2_amd64.AppImage"), asset("windows-x86_64", "Diffy_0.0.2_x64-setup.exe")],
  });
  assert.deepEqual(Object.keys(m.platforms), ["linux-x86_64", "windows-x86_64"]);
  assert.equal(m.platforms["windows-x86_64"].url, "https://example.invalid/Diffy_0.0.2_x64-setup.exe");

  const both = [asset("linux-x86_64", "Diffy_0.0.2_amd64.AppImage"), asset("windows-x86_64", "Diffy_0.0.2_x64-setup.exe")];
  both[1].data = Buffer.from("changed");
  assert.throws(
    () => buildManifest({ version: "0.0.2", publicKey: pair.publicKey, notes: "", pubDate: new Date(0), assets: both }),
    /Diffy_0\.0\.2_x64-setup\.exe: the signature does not match the file/,
    "one bad platform refuses the whole manifest",
  );
  const twice = [asset("linux-x86_64", "Diffy_0.0.2_amd64.AppImage"), asset("linux-x86_64", "Diffy_0.0.2_amd64.AppImage")];
  assert.throws(() => buildManifest({ version: "0.0.2", publicKey: pair.publicKey, notes: "", pubDate: new Date(0), assets: twice }), /linux-x86_64 is in the manifest twice/);
  assert.throws(() => buildManifest({ version: "0.0.2", publicKey: pair.publicKey, notes: "", pubDate: new Date(0), assets: [] }), /no file/);
});

test("the manifest is refused when the signed version or file is not the release, or the version is missing (Q73)", () => {
  const pair = keyPair();
  const data = Buffer.from("app");
  const make = (signature) => ({
    version: "0.0.2",
    publicKey: pair.publicKey,
    notes: "",
    pubDate: new Date(0),
    assets: [{ target: "linux-x86_64", fileName: "Diffy_0.0.2_amd64.AppImage", data, signature, url: "https://example.invalid/a" }],
  });
  assert.throws(() => buildManifest(make(signText(pair, data, comment("0.0.1")))), /signed for version 0\.0\.1, not 0\.0\.2/);
  assert.throws(() => buildManifest(make(signText(pair, data, comment(null)))), /has no signed version/);
  assert.throws(() => buildManifest(make(signText(pair, data, comment("0.0.2", "other.AppImage")))), /signed for the file other\.AppImage/);
  assert.equal(buildManifest(make(signText(pair, data, comment("0.0.2")))).version, "0.0.2");
});

// The command

function run(...args) {
  return spawnSync(process.execPath, [SCRIPT, ...args], { encoding: "utf8" });
}

test("the version command prints the outputs for the workflow, and exits 1 on a refused version", () => {
  const dir = mkdtempSync(join(tmpdir(), "release-"));
  try {
    const write = (v) => {
      const f = files(v, v, v);
      writeFileSync(join(dir, "Cargo.toml"), f.cargoToml);
      writeFileSync(join(dir, "tauri.conf.json"), f.tauriConf);
      writeFileSync(join(dir, "package.json"), f.packageJson);
      writeFileSync(join(dir, "package-lock.json"), f.packageLock);
    };
    writeFileSync(join(dir, "tags"), "v0.0.1\nchannel-prerelease\n");
    const args = ["version", "--cargo", join(dir, "Cargo.toml"), "--tauri", join(dir, "tauri.conf.json"), "--package", join(dir, "package.json"), "--package-lock", join(dir, "package-lock.json"), "--tags", join(dir, "tags")];

    write("0.0.2");
    let r = run(...args);
    assert.equal(r.status, 0, r.stderr);
    assert.equal(r.stdout, "version=0.0.2\ntag=v0.0.2\nprerelease=true\n");

    write("0.0.0");
    r = run(...args);
    assert.equal(r.status, 1);
    assert.match(r.stderr, /0\.0\.0 is the developer version/);
    assert.equal(run(...args, "--dry-run").status, 0);

    r = run("version");
    assert.equal(r.status, 1);
    assert.match(r.stderr, /usage/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("the manifest command writes latest.json, and exits 1 with another public key", () => {
  const dir = mkdtempSync(join(tmpdir(), "release-"));
  try {
    const out = join(dir, "latest.json");
    const conf = (key) => {
      writeFileSync(join(dir, "tauri.conf.json"), JSON.stringify({ plugins: { updater: { pubkey: key } } }));
      return join(dir, "tauri.conf.json");
    };
    const args = (config) => [
      "manifest",
      "--version", "0.0.1",
      "--asset", `linux-x86_64=${join(FIXTURES, "Diffy_0.0.1_amd64.AppImage")}`,
      "--config", config,
      "--base-url", "https://example.invalid/v0.0.1",
      "--notes", "Pre-release v0.0.1.",
      "--out", out,
    ];

    let r = run(...args(conf(fixture.publicKey.trim())));
    assert.equal(r.status, 0, r.stderr);
    const m = JSON.parse(readFileSync(out, "utf8"));
    assert.equal(m.version, "0.0.1");
    assert.equal(m.platforms["linux-x86_64"].signature, fixture.signature.trim(), "the signature is the file next to the asset");
    assert.equal(m.platforms["linux-x86_64"].url, "https://example.invalid/v0.0.1/Diffy_0.0.1_amd64.AppImage");
    assert.ok(!Number.isNaN(Date.parse(m.pub_date)));

    rmSync(out);
    r = run(...args(conf(keyPair().publicKey)));
    assert.equal(r.status, 1);
    assert.match(r.stderr, /key ID/);
    assert.throws(() => readFileSync(out), /ENOENT/, "no manifest on a failure");

    r = run(...args(conf("")));
    assert.equal(r.status, 1);
    assert.match(r.stderr, /public key/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

// The "Publish the release" step of release.yml, run under bash with a
// stand-in gh that logs each call (#523). The step itself never runs in a
// pull request, so this is its only test before a release.
function publishStep() {
  const yml = readFileSync(join(fileURLToPath(new URL(".", import.meta.url)), "..", "..", ".github", "workflows", "release.yml"), "utf8");
  const start = yml.indexOf("      - name: Publish the release");
  assert.ok(start >= 0, "release.yml has the publish step");
  const lines = yml.slice(yml.indexOf("        run: |\n", start) + "        run: |\n".length).split("\n");
  const body = [];
  for (const line of lines) {
    if (line.trim() !== "" && !line.startsWith("          ")) break;
    body.push(line.slice(10));
  }
  return body.join("\n");
}

function runPublish({ prerelease, channelExists = false, uploadFailures = 0 }) {
  const dir = mkdtempSync(join(tmpdir(), "diffy-publish-"));
  try {
    const version = prerelease ? "0.0.2" : "0.1.0";
    // gh is a shell function, so the test needs no executable file (a temporary
    // folder can be mounted noexec).
    const stub = `gh() {
  echo "gh $*" >> "$LOG"
  if [ "$1 $2" = "release view" ]; then [ "$CHANNEL_EXISTS" = 1 ]; return; fi
  if [ "$1 $2" = "release upload" ]; then
    local n; n=$(cat "$COUNT" 2>/dev/null || echo 0); echo $((n + 1)) > "$COUNT"
    [ "$n" -ge "$UPLOAD_FAILURES" ] || { echo "HTTP 502" >&2; return 1; }
  fi
}
sleep() { echo "sleep $*" >> "$LOG"; }
`;
    const r = spawnSync("bash", ["-eo", "pipefail", "-c", stub + publishStep()], {
      encoding: "utf8",
      env: {
        PATH: process.env.PATH,
        LOG: join(dir, "log"),
        COUNT: join(dir, "count"),
        CHANNEL_EXISTS: channelExists ? "1" : "0",
        UPLOAD_FAILURES: String(uploadFailures),
        RUNNER_TEMP: "/T",
        GITHUB_SHA: "abc",
        VERSION: version,
        TAG: `v${version}`,
        PRERELEASE: String(prerelease),
      },
    });
    let log = "";
    try {
      log = readFileSync(join(dir, "log"), "utf8");
    } catch {}
    return { status: r.status, stdout: r.stdout, calls: log.trim().split("\n").filter(Boolean) };
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

const bashOnly = { skip: process.platform === "win32" ? "the step runs in bash on Linux" : false };
const uploads = (calls) => calls.filter((c) => c.startsWith("gh release upload channel-prerelease /T/latest.json --clobber"));

test("the publish step creates the channel when it is missing, and uploads latest.json", bashOnly, () => {
  const r = runPublish({ prerelease: true });
  assert.equal(r.status, 0);
  assert.match(r.calls[0], /^gh release create v0\.0\.2 .* --prerelease --latest=false$/);
  assert.ok(r.calls.some((c) => c.startsWith("gh release create channel-prerelease --target abc")));
  assert.equal(uploads(r.calls).length, 1);
});

test("the publish step keeps an existing channel and replaces its latest.json", bashOnly, () => {
  const r = runPublish({ prerelease: true, channelExists: true });
  assert.equal(r.status, 0);
  assert.ok(!r.calls.some((c) => c.startsWith("gh release create channel-prerelease")));
  assert.equal(uploads(r.calls).length, 1);
});

test("a stable release is the latest release with its own latest.json, and moves the channel too", bashOnly, () => {
  const r = runPublish({ prerelease: false, channelExists: true });
  assert.equal(r.status, 0);
  assert.match(r.calls[0], /^gh release create v0\.1\.0 .*\/T\/latest\.json --verify-tag .* --latest$/);
  assert.equal(uploads(r.calls).length, 1);
});

test("a failed upload of latest.json is tried again", bashOnly, () => {
  const r = runPublish({ prerelease: true, channelExists: true, uploadFailures: 2 });
  assert.equal(r.status, 0);
  assert.equal(uploads(r.calls).length, 3);
  const waits = r.calls.filter((c) => c.startsWith("sleep"));
  assert.deepEqual(waits, ["sleep 15", "sleep 15"], "a wait of 15 s before each new try");
});

test("after the last try, the step fails and names the artifact to upload by hand", bashOnly, () => {
  const r = runPublish({ prerelease: true, channelExists: true, uploadFailures: 9 });
  assert.notEqual(r.status, 0);
  assert.equal(uploads(r.calls).length, 3);
  assert.match(r.stdout, /::error::.*diffy-release-manifest/);
  assert.equal(r.calls.at(-1), "gh release upload channel-prerelease /T/latest.json --clobber", "no wait after the last try");
});

const CHANGELOG = `# Changelog

## [Unreleased]

## [1.3.0] - 2027-01-02

The intro.

### Changed

- Faster

### Added

- **New** thing

## [1.2.0] - 2026-12-29

### Fixed

- Old
`;
const DOWNLOADS = "https://github.com/daniel-kindl/diffy/releases/download/v1.3.0";

test("the text of a release has its changes, the files and no other version", () => {
  const notes = releaseNotes({ version: "1.3.0", changelog: CHANGELOG, baseUrl: DOWNLOADS });
  assert.ok(notes.startsWith("The intro.\n\n### New\n\n- **New** thing\n\n### Better\n\n- Faster\n\n### Download\n"));
  assert.ok(notes.includes(`[Diffy_1.3.0_amd64.AppImage](${DOWNLOADS}/Diffy_1.3.0_amd64.AppImage)`));
  assert.ok(notes.includes(`[Diffy_1.3.0_x64-setup.exe](${DOWNLOADS}/Diffy_1.3.0_x64-setup.exe)`));
  assert.ok(notes.includes("(https://github.com/daniel-kindl/diffy/blob/main/CHANGELOG.md)"));
  assert.ok(!notes.includes("Old"));
});

test("a version with no text in the changelog has no release", () => {
  const notes = (version, changelog) => () => releaseNotes({ version, changelog, baseUrl: DOWNLOADS });
  assert.throws(notes("1.4.0", CHANGELOG), /no heading/);
  assert.throws(notes("1.0.0", "## [1.0.0]\n### Added\n- One\n"), /no heading/);
  assert.throws(notes("1.0.0", "## [1.0.0] - 2026-12-27\n"), /says nothing/);
});

test("the notes command writes the text of each released version", () => {
  const dir = mkdtempSync(join(tmpdir(), "release-notes-"));
  try {
    const out = join(dir, "notes.md");
    const run = (version) =>
      spawnSync(process.execPath, [SCRIPT, "notes", "--version", version, "--changelog", join(HERE, "..", "..", "CHANGELOG.md"), "--base-url", DOWNLOADS, "--out", out], { encoding: "utf8" });
    const done = run("1.2.0");
    assert.equal(done.status, 0, done.stderr);
    assert.match(readFileSync(out, "utf8"), /### New\n\n- /);
    assert.equal(run("9.9.9").status, 1);
  } finally {
    rmSync(dir, { recursive: true });
  }
});
