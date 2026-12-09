#!/usr/bin/env node
// The release helpers of .github/workflows/release.yml (Q36, Q52, Q72, Q73).
//
//   node scripts/local/release-manifest.mjs channel <version>
//     Prints `prerelease` or `stable`. Refuses 0.0.0 and anything that is not a
//     version.
//   node scripts/local/release-manifest.mjs public-key <tauri.conf.json>
//     Prints the minisign public key file from `plugins.updater.pubkey` of the
//     app. Refuses an empty key.
//   node scripts/local/release-manifest.mjs manifest <version> <appimage> <url-base>
//     Prints latest.json for the AppImage and its .sig file. Refuses a signature
//     that does not name the version.

import { readFileSync } from "node:fs";
import { basename } from "node:path";
import { pathToFileURL } from "node:url";

// SemVer 2.0.0 with a pre-release part and no build part. The bundler and the
// updater compare the version, and a build part would be ignored there.
const VERSION =
  /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-((?:0|[1-9]\d*|\d*[A-Za-z-][0-9A-Za-z-]*)(?:\.(?:0|[1-9]\d*|\d*[A-Za-z-][0-9A-Za-z-]*))*))?$/;

/** The channel of a version: a v0.0.x version or a pre-release part is a
 * pre-release (Q36). */
export function channelOf(version) {
  const m = typeof version === "string" ? VERSION.exec(version) : null;
  if (!m) throw new Error(`not a release version: ${JSON.stringify(version)}`);
  const [, major, minor, patch, pre] = m;
  if (major === "0" && minor === "0" && patch === "0") {
    throw new Error("version 0.0.0 is the developer build");
  }
  return pre !== undefined || (major === "0" && minor === "0") ? "prerelease" : "stable";
}

/** The version in the trusted comment of a signature from `tauri build`, or
 * null. */
export function signedVersion(signature) {
  const text = Buffer.from(signature.trim(), "base64").toString("utf8");
  const trusted = text.split("\n").find((l) => l.startsWith("trusted comment: "));
  if (!trusted) return null;
  for (const field of trusted.slice("trusted comment: ".length).split("\t")) {
    if (field.startsWith("version:")) return field.slice("version:".length);
  }
  return null;
}

/** The update manifest of one AppImage. */
export function manifest({ version, signature, url, pubDate }) {
  const signed = signedVersion(signature);
  if (signed === null) throw new Error("the signature has no version (Q73)");
  if (signed !== version) {
    throw new Error(`the signature is for version ${signed}, not ${version} (Q73)`);
  }
  return {
    version,
    pub_date: pubDate,
    platforms: { "linux-x86_64-appimage": { signature: signature.trim(), url } },
  };
}

/** The minisign public key file from `plugins.updater.pubkey` of
 * tauri.conf.json. */
export function publicKeyFile(path) {
  const key = JSON.parse(readFileSync(path, "utf8"))?.plugins?.updater?.pubkey;
  if (typeof key !== "string" || key.trim() === "") {
    throw new Error(
      "the app has no public key: set plugins.updater.pubkey in tauri.conf.json first (Q52)",
    );
  }
  const text = Buffer.from(key, "base64").toString("utf8");
  if (!text.startsWith("untrusted comment: minisign public key")) {
    throw new Error("the pubkey is not a minisign public key from `tauri signer generate`");
  }
  return text.endsWith("\n") ? text : `${text}\n`;
}

function main(args) {
  const [command, ...rest] = args;
  if (command === "channel" && rest.length === 1) {
    return `${channelOf(rest[0])}\n`;
  }
  if (command === "public-key" && rest.length === 1) {
    return publicKeyFile(rest[0]);
  }
  if (command === "manifest" && rest.length === 3) {
    const [version, appimage, urlBase] = rest;
    channelOf(version);
    const m = manifest({
      version,
      signature: readFileSync(`${appimage}.sig`, "utf8"),
      url: `${urlBase}/${basename(appimage)}`,
      pubDate: new Date().toISOString(),
    });
    return `${JSON.stringify(m, null, 2)}\n`;
  }
  throw new Error(
    "usage: release-manifest.mjs channel <version> | public-key <tauri.conf.json> | manifest <version> <appimage> <url-base>",
  );
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  try {
    process.stdout.write(main(process.argv.slice(2)));
  } catch (e) {
    console.error(`release-manifest: ${e.message}`);
    process.exit(1);
  }
}
