#!/usr/bin/env node
// The checks of the release workflow (#492). The workflow only reads the
// version: a reviewed pull request sets it before each release.
//
//   node scripts/local/release.mjs version --cargo Cargo.toml --tauri apps/desktop/tauri.conf.json \
//     --package apps/desktop/ui/package.json --package-lock apps/desktop/ui/package-lock.json \
//     --tags <file> [--dry-run]
//
// prints `version=`, `tag=` and `prerelease=` lines for GITHUB_OUTPUT. It
// exits with 1 when the four files do not have the same version. Without
// --dry-run, it also exits with 1 when the version is 0.0.0, when its tag
// exists, or when it is not higher than each released version. CI checks
// Cargo.lock with --locked.
//
//   node scripts/local/release.mjs manifest --version <v> \
//     --asset linux-x86_64=<AppImage> [--asset windows-x86_64=<setup.exe>] \
//     (--config apps/desktop/tauri.conf.json | --pubkey-file <file>) --base-url <release download URL> \
//     --notes <text> --out latest.json
//
// verifies the minisign signature of each file (the file next to it, with
// `.sig`) with the public key, checks that each signature is for this version
// and this file (Q73), and writes one update manifest for all platforms (Q50,
// Q72). The URL of a file is <base-url>/<file name>. It exits with 1, and
// writes nothing, when one file fails. The format of the manifest is the one
// that tauri-plugin-updater 2.14.1 reads (`RemoteRelease` in src/updater.rs).

//
//   node scripts/local/release.mjs notes --version <v> --changelog CHANGELOG.md --base-url <URL> --out <file>
//
// writes the text of the GitHub release: what CHANGELOG.md says about the
// version, and the two files to download. It exits with 1 when CHANGELOG.md
// says nothing about the version.

import { createHash, createPublicKey, verify } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { basename } from "node:path";
import { pathToFileURL } from "node:url";

import { KINDS, readChangelog } from "../../apps/desktop/ui/src/changelog.ts";

const NUM = "(0|[1-9]\\d*)";
const PRE_ID = "(?:0|[1-9]\\d*|\\d*[A-Za-z-][0-9A-Za-z-]*)";
const VERSION = new RegExp(`^${NUM}\\.${NUM}\\.${NUM}(?:-(${PRE_ID}(?:\\.${PRE_ID})*))?$`);

/** A SemVer 2.0 version without build metadata. */
export function parseVersion(text) {
  const m = VERSION.exec(text);
  if (!m) throw new Error(`"${text}" is not a version (MAJOR.MINOR.PATCH or MAJOR.MINOR.PATCH-PRE)`);
  return { major: Number(m[1]), minor: Number(m[2]), patch: Number(m[3]), pre: m[4] ? m[4].split(".") : [] };
}

function comparePre(a, b) {
  if (a.length === 0 || b.length === 0) return b.length - a.length; // a release is higher
  for (let i = 0; i < Math.min(a.length, b.length); i++) {
    const na = /^\d+$/.test(a[i]);
    const nb = /^\d+$/.test(b[i]);
    if (na && nb && Number(a[i]) !== Number(b[i])) return Number(a[i]) - Number(b[i]);
    if (na !== nb) return na ? -1 : 1; // a number is lower than a word
    if (!na && a[i] !== b[i]) return a[i] < b[i] ? -1 : 1;
  }
  return a.length - b.length;
}

/** -1, 0 or 1, in the SemVer order. */
export function compareVersions(a, b) {
  const x = parseVersion(a);
  const y = parseVersion(b);
  const d = x.major - y.major || x.minor - y.minor || x.patch - y.patch || comparePre(x.pre, y.pre);
  return Math.sign(d);
}

function cargoVersion(text) {
  const section = /^\[workspace\.package\]\s*$([\s\S]*?)(?=^\[|(?![\s\S]))/m.exec(text);
  const m = section && /^version\s*=\s*"([^"]*)"\s*$/m.exec(section[1]);
  if (!m) throw new Error("Cargo.toml has no version in [workspace.package]");
  return m[1];
}

/**
 * The version to release, from the files that the version pull request
 * changes, and the tags of the repository.
 */
export function releaseVersion({ cargoToml, tauriConf, packageJson, packageLock, tags, dryRun = false }) {
  const cargo = cargoVersion(cargoToml);
  const tauri = JSON.parse(tauriConf).version;
  const pkg = JSON.parse(packageJson).version;
  if (cargo !== tauri || cargo !== pkg) {
    throw new Error(`the versions differ: Cargo.toml has ${cargo}, tauri.conf.json has ${tauri}, package.json has ${pkg}`);
  }
  const lock = JSON.parse(packageLock);
  for (const v of [lock.version, lock.packages?.[""]?.version]) {
    if (v !== cargo) throw new Error(`package-lock.json has ${v}, not ${cargo}: run npm install in apps/desktop/ui`);
  }
  const v = parseVersion(cargo);
  const tag = `v${cargo}`;
  // The same rule as check_channel in apps/desktop/src/updates.rs (Q36).
  const prerelease = v.pre.length > 0 || (v.major === 0 && v.minor === 0);
  // A dry run publishes nothing, so the tags do not matter.
  if (dryRun) return { version: cargo, tag, prerelease };
  if (cargo === "0.0.0") throw new Error("0.0.0 is the developer version: set the release version in a pull request first");
  if (tags.includes(tag)) throw new Error(`the tag ${tag} exists`);
  for (const t of tags) {
    if (!t.startsWith("v")) continue;
    try {
      parseVersion(t.slice(1));
    } catch {
      continue; // not a release tag
    }
    if (compareVersions(cargo, t.slice(1)) <= 0) throw new Error(`${cargo} is not higher than ${t}`);
  }
  return { version: cargo, tag, prerelease };
}

function minisignLines(base64Text, what) {
  const text = Buffer.from(base64Text.trim(), "base64").toString("utf8");
  const lines = text.split("\n").map((l) => l.replace(/\r$/, ""));
  if (!lines[0]?.startsWith("untrusted comment: ")) throw new Error(`the ${what} is not a minisign ${what}`);
  return lines;
}

/** The key ID and the Ed25519 key of a public key of `tauri signer generate`. */
export function readPublicKey(base64Text) {
  let raw;
  try {
    raw = Buffer.from(minisignLines(base64Text, "public key")[1] ?? "", "base64");
  } catch {
    throw new Error("the public key is not a minisign public key");
  }
  if (raw.length !== 42 || raw.subarray(0, 2).toString() !== "Ed") {
    throw new Error("the public key is not a minisign public key");
  }
  return { keyId: raw.subarray(2, 10), key: raw.subarray(10) };
}

function ed25519(key) {
  return createPublicKey({ key: { kty: "OKP", crv: "Ed25519", x: key.toString("base64url") }, format: "jwk" });
}

/**
 * Verify a signature of `tauri signer sign` (base64 of the minisign text) as
 * minisign does: the signature of the file, then the global signature, which
 * covers the trusted comment. Returns the fields of the trusted comment.
 */
export function verifySignature({ publicKey, signature, data }) {
  const pk = readPublicKey(publicKey);
  const lines = minisignLines(signature, "signature");
  const sigLine = Buffer.from(lines[1] ?? "", "base64");
  const commentLine = lines[2] ?? "";
  const global = Buffer.from(lines[3] ?? "", "base64");
  if (sigLine.length !== 74 || !commentLine.startsWith("trusted comment: ") || global.length !== 64) {
    throw new Error("the signature is not a minisign signature");
  }
  const alg = sigLine.subarray(0, 2).toString();
  if (alg !== "Ed" && alg !== "ED") throw new Error(`the signature algorithm ${alg} is not known`);
  if (!sigLine.subarray(2, 10).equals(pk.keyId)) {
    throw new Error(
      `the key ID of the signature (${Buffer.from(sigLine.subarray(2, 10)).reverse().toString("hex").toUpperCase()}) is not the key ID of the public key (${Buffer.from(pk.keyId).reverse().toString("hex").toUpperCase()})`,
    );
  }
  const key = ed25519(pk.key);
  const sig = sigLine.subarray(10);
  const message = alg === "ED" ? createHash("blake2b512").update(data).digest() : data;
  if (!verify(null, message, key, sig)) throw new Error("the signature does not match the file");
  const trusted = commentLine.slice("trusted comment: ".length);
  if (!verify(null, Buffer.concat([sig, Buffer.from(trusted)]), key, global)) {
    throw new Error("the trusted comment is not signed");
  }
  return Object.fromEntries(
    trusted.split("\t").map((f) => {
      const i = f.indexOf(":");
      return i < 0 ? [f, ""] : [f.slice(0, i), f.slice(i + 1)];
    }),
  );
}

function checkAsset(version, publicKey, { fileName, data, signature }) {
  const fields = verifySignature({ publicKey, signature, data });
  if (fields.version === undefined) throw new Error("the signature has no signed version (Q73)");
  if (fields.version !== version) throw new Error(`the file is signed for version ${fields.version}, not ${version} (Q73)`);
  if (fields.file !== fileName) throw new Error(`the signature is signed for the file ${fields.file}, not ${fileName}`);
}

/**
 * The update manifest (latest.json) of one release, after the checks. Each
 * asset is the file of one updater target, for example `linux-x86_64` (the
 * AppImage) or `windows-x86_64` (the NSIS installer).
 */
export function buildManifest({ version, publicKey, notes, pubDate, assets }) {
  if (assets.length === 0) throw new Error("the manifest has no file");
  const platforms = {};
  for (const asset of assets) {
    if (asset.target in platforms) throw new Error(`${asset.target} is in the manifest twice`);
    try {
      checkAsset(version, publicKey, asset);
    } catch (e) {
      throw new Error(`${asset.fileName}: ${e.message}`);
    }
    platforms[asset.target] = { signature: asset.signature.trim(), url: asset.url };
  }
  return { version, notes, pub_date: pubDate.toISOString(), platforms };
}

/** The text of the GitHub release of a version. */
export function releaseNotes({ version, changelog, baseUrl }) {
  const entry = readChangelog(changelog).find((v) => v.name === version);
  if (!entry?.date) throw new Error(`CHANGELOG.md has no heading "## [${version}] - <date>"`);
  const blocks = KINDS.filter(([kind]) => entry.changes[kind]?.length).map(
    ([kind, title]) => `### ${title}\n\n${entry.changes[kind].map((c) => `- ${c}`).join("\n")}`,
  );
  if (!entry.intro && blocks.length === 0) throw new Error(`CHANGELOG.md says nothing about ${version}`);
  const file = (name) => `[${name}](${baseUrl.replace(/\/+$/, "")}/${name})`;
  const docs = `${baseUrl.replace(/\/releases\/.*$/, "")}/blob/main`;
  return `${[
    ...(entry.intro ? [entry.intro] : []),
    ...blocks,
    `### Download

| System | File |
| --- | --- |
| Linux | ${file(`Diffy_${version}_amd64.AppImage`)} |
| Windows | ${file(`Diffy_${version}_x64-setup.exe`)} |

The installer has no Authenticode signature, so Windows SmartScreen warns. An installed Diffy updates itself.`,
    `[Full changelog](${docs}/CHANGELOG.md) · [Known limitations](${docs}/docs/release-notes.md#known-limitations)`,
  ].join("\n\n")}\n`;
}

function options(args, names, flags = [], lists = []) {
  const out = Object.fromEntries(lists.map((l) => [l, []]));
  for (let i = 0; i < args.length; i++) {
    const name = args[i].replace(/^--/, "");
    if (flags.includes(name)) out[name] = true;
    else if (lists.includes(name) && i + 1 < args.length) out[name].push(args[++i]);
    else if (names.includes(name) && i + 1 < args.length) out[name] = args[++i];
    else throw new Error(`unknown argument ${args[i]}`);
  }
  return out;
}

const USAGE = "usage: release.mjs version --cargo F --tauri F --package F --package-lock F --tags F [--dry-run] | release.mjs manifest --version V --asset TARGET=F... (--config F | --pubkey-file F) --base-url U --notes T --out F | release.mjs notes --version V --changelog F --base-url U --out F";

function main([command, ...args]) {
  if (command === "version") {
    const o = options(args, ["cargo", "tauri", "package", "package-lock", "tags"], ["dry-run"]);
    if (!o.cargo || !o.tauri || !o.package || !o["package-lock"] || !o.tags) throw new Error(USAGE);
    const r = releaseVersion({
      cargoToml: readFileSync(o.cargo, "utf8"),
      tauriConf: readFileSync(o.tauri, "utf8"),
      packageJson: readFileSync(o.package, "utf8"),
      packageLock: readFileSync(o["package-lock"], "utf8"),
      tags: readFileSync(o.tags, "utf8").split("\n").map((t) => t.trim()).filter(Boolean),
      dryRun: o["dry-run"] === true,
    });
    process.stdout.write(`version=${r.version}\ntag=${r.tag}\nprerelease=${r.prerelease}\n`);
    return 0;
  }
  if (command === "manifest") {
    const o = options(args, ["version", "config", "pubkey-file", "base-url", "notes", "out"], [], ["asset"]);
    if (!o.version || o.asset.length === 0 || !o["base-url"] || o.notes === undefined || !o.out || !(o.config || o["pubkey-file"])) {
      throw new Error(USAGE);
    }
    const publicKey = o.config
      ? (JSON.parse(readFileSync(o.config, "utf8")).plugins?.updater?.pubkey ?? "")
      : readFileSync(o["pubkey-file"], "utf8");
    const assets = o.asset.map((a) => {
      const i = a.indexOf("=");
      if (i <= 0) throw new Error(`--asset ${a} is not TARGET=FILE`);
      const file = a.slice(i + 1);
      const fileName = basename(file);
      return {
        target: a.slice(0, i),
        fileName,
        data: readFileSync(file),
        signature: readFileSync(`${file}.sig`, "utf8"),
        url: `${o["base-url"].replace(/\/+$/, "")}/${encodeURIComponent(fileName)}`,
      };
    });
    const manifest = buildManifest({ version: o.version, publicKey, notes: o.notes, pubDate: new Date(), assets });
    writeFileSync(o.out, JSON.stringify(manifest, null, 2) + "\n");
    return 0;
  }
  if (command === "notes") {
    const o = options(args, ["version", "changelog", "base-url", "out"]);
    if (!o.version || !o.changelog || !o["base-url"] || !o.out) throw new Error(USAGE);
    const text = releaseNotes({
      version: o.version,
      changelog: readFileSync(o.changelog, "utf8"),
      baseUrl: o["base-url"],
    });
    writeFileSync(o.out, text);
    return 0;
  }
  throw new Error(USAGE);
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  try {
    process.exitCode = main(process.argv.slice(2));
  } catch (e) {
    console.error(`release: ${e.message}`);
    process.exitCode = 1;
  }
}
