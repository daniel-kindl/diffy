// Record one GitHub REST answer as a test fixture (G-05, map decision D2).
//
// Only the owner runs this, by hand, on a test repository. It never runs in
// CI: it refuses when CI or GITHUB_ACTIONS is set. It sends only GET to
// https://api.github.com, with the token from the GH_TOKEN environment
// variable. It never prints the token. It keeps only the allowed headers and
// removes token-like strings from the headers and the body before it writes.
// A person reads each file before it is committed.
//
//   GH_TOKEN=... node scripts/local/record-github-fixtures.mjs <api path> <name>
//
// It writes crates/diffy-providers/tests/fixtures/github/<name>.json and
// refuses to replace a file that exists.

import { existsSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

const API = "https://api.github.com/";
const OUT = resolve(import.meta.dirname, "../../crates/diffy-providers/tests/fixtures/github");

/** The headers that a fixture keeps: as the Rust transport keeps them. */
export const KEPT = [
  "link",
  "retry-after",
  "x-github-sso",
  "x-ratelimit-limit",
  "x-ratelimit-remaining",
  "x-ratelimit-reset",
  "x-ratelimit-resource",
  "x-ratelimit-used",
];

// Token-like strings. Each one stops at a character that a token does not
// have, so a quote or a brace of a one-line JSON body stays. The headers are
// kept by name (see KEPT), so an Authorization header is never written.
const PATTERNS = [
  /\bgh[pousr]_[A-Za-z0-9]{10,}/g,
  /\bgithub_pat_[A-Za-z0-9_]{10,}/g,
  /\bbearer\s+[A-Za-z0-9._~+/=-]+/gi,
];

/** The text with the token and token-like strings replaced by "[removed]". */
export function scrub(text, token) {
  let out = String(text);
  if (token) out = out.split(token).join("[removed]");
  for (const p of PATTERNS) out = out.replace(p, "[removed]");
  return out;
}

/** The allowed headers, with lower-case names and scrubbed values. */
export function keepHeaders(headers, token) {
  const kept = {};
  for (const [name, value] of headers) {
    const lower = name.toLowerCase();
    if (KEPT.includes(lower)) kept[lower] = scrub(value, token);
  }
  return kept;
}

/** The fixture envelope: provenance, status, headers and body. */
export function buildFixture({ status, headers, body, token, date, path }) {
  const text = scrub(body, token);
  let parsed;
  try {
    parsed = JSON.parse(text);
  } catch {
    parsed = text;
  }
  return {
    provenance: `recorded ${date} by the owner from GET ${API}${scrub(path, token)}; a person checked it`,
    status,
    headers: keepHeaders(headers, token),
    body: parsed,
  };
}

/** Check the run before anything is sent. `error` says why it cannot run. */
export function plan(env, args) {
  if (env.CI || env.GITHUB_ACTIONS) {
    return { error: "this script does not run in CI: only the owner runs it, by hand" };
  }
  const rest = [...args];
  const m = rest.indexOf("--method");
  let method = "GET";
  if (m >= 0) {
    method = String(rest[m + 1] ?? "").toUpperCase();
    rest.splice(m, 2);
  }
  if (method !== "GET") return { error: "this script sends only GET" };
  if (rest.length !== 2) return { error: "usage: GH_TOKEN=... node record-github-fixtures.mjs <api path> <name>" };
  if (!env.GH_TOKEN) return { error: "set GH_TOKEN to the token of a test account" };
  const [path, name] = rest;
  if (/^[a-z]+:/i.test(path) || path.startsWith("//") || path.includes("..") || path.startsWith("/")) {
    return { error: "give a path on https://api.github.com, for example repos/o/r/pulls/1" };
  }
  if (!/^[a-z0-9][a-z0-9-]*$/.test(name)) {
    return { error: "the name has only a-z, 0-9 and -, for example pull-1" };
  }
  return { method, url: API + path, path, name, token: env.GH_TOKEN };
}

async function main() {
  const p = plan(process.env, process.argv.slice(2));
  if (p.error) {
    console.error(p.error);
    return 2;
  }
  const file = join(OUT, `${p.name}.json`);
  if (existsSync(file)) {
    console.error(`${p.name}.json exists: choose another name`);
    return 2;
  }
  let response;
  try {
    response = await fetch(p.url, {
      method: "GET",
      redirect: "error",
      headers: {
        Accept: "application/vnd.github+json",
        Authorization: `Bearer ${p.token}`,
        "X-GitHub-Api-Version": "2022-11-28",
        "User-Agent": "diffy",
      },
    });
  } catch (error) {
    console.error(`the request failed: ${scrub(error?.message ?? "unknown", p.token)}`);
    return 1;
  }
  const fixture = buildFixture({
    status: response.status,
    headers: response.headers,
    body: await response.text(),
    token: p.token,
    date: new Date().toISOString().slice(0, 10),
    path: p.path,
  });
  writeFileSync(file, `${JSON.stringify(fixture, null, 2)}\n`);
  console.log(`wrote ${p.name}.json (status ${fixture.status}): read it before you commit it`);
  return 0;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  process.exitCode = await main();
}
