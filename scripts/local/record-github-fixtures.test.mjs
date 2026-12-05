import { test } from "node:test";
import assert from "node:assert/strict";
import { buildFixture, keepHeaders, plan, scrub } from "./record-github-fixtures.mjs";

const TOKEN = "gho_" + "x".repeat(36);
const ENV = { GH_TOKEN: TOKEN };

test("the scrub removes the token, token-like strings and bearer values", () => {
  const text = [
    `token ${TOKEN}`,
    "ghp_" + "a".repeat(36),
    "github_pat_" + "b".repeat(40),
    "Authorization: Bearer abc.def",
    "bearer something",
    "the token itself: secret-value-1",
  ].join("\n");
  const out = scrub(text, "secret-value-1");
  for (const bad of [TOKEN, "ghp_", "github_pat_", "abc.def", "something", "secret-value-1"]) {
    assert.ok(!out.includes(bad), `${bad} is in ${out}`);
  }
  // The word may stay; the value after it goes.
  assert.ok(out.includes("Authorization: [removed]"), out);
  assert.ok(out.includes("[removed]"));
  assert.equal(scrub("plain text", "secret-value-1"), "plain text");
});

test("only the allowed headers are written, in lower case", () => {
  const headers = keepHeaders(
    new Map([
      ["Link", '<https://api.github.com/x?page=2>; rel="next"'],
      ["X-RateLimit-Remaining", "10"],
      ["Set-Cookie", "session=1"],
      ["Authorization", `Bearer ${TOKEN}`],
      ["X-GitHub-Request-Id", "AB:CD"],
      ["Retry-After", "5"],
    ]),
    TOKEN,
  );
  assert.deepEqual(Object.keys(headers).sort(), ["link", "retry-after", "x-ratelimit-remaining"]);
});

test("a fixture names its source and has no token", () => {
  const f = buildFixture({
    status: 200,
    headers: new Map([["x-ratelimit-remaining", "1"]]),
    body: `{"message":"${TOKEN}"}`,
    token: TOKEN,
    date: "2026-12-05",
    path: "repos/o/r/pulls/1",
  });
  assert.match(f.provenance, /^recorded 2026-12-05 by the owner/);
  assert.equal(f.status, 200);
  assert.ok(!JSON.stringify(f).includes(TOKEN));
  assert.deepEqual(f.body, { message: "[removed]" });
  // A body that is not JSON is kept as text.
  const t = buildFixture({ status: 502, headers: new Map(), body: "Server Error", token: TOKEN, date: "d", path: "p" });
  assert.equal(t.body, "Server Error");
});

test("a write method or another host is refused", () => {
  assert.match(plan(ENV, ["repos/o/r/pulls/1", "out", "--method", "POST"]).error, /only GET/);
  assert.match(plan(ENV, ["https://evil.example/x", "out"]).error, /api.github.com/);
  assert.match(plan(ENV, ["//evil.example/x", "out"]).error, /api.github.com/);
  assert.match(plan(ENV, ["repos/o/r", "../escape"]).error, /name/);
  const ok = plan(ENV, ["repos/o/r/pulls/1", "pull-1"]);
  assert.equal(ok.error, undefined);
  assert.equal(ok.url, "https://api.github.com/repos/o/r/pulls/1");
  assert.equal(ok.method, "GET");
  assert.equal(ok.name, "pull-1");
});

test("it refuses to run in CI or with no token", () => {
  assert.match(plan({ ...ENV, CI: "true" }, ["repos/o/r", "out"]).error, /CI/);
  assert.match(plan({ ...ENV, GITHUB_ACTIONS: "true" }, ["repos/o/r", "out"]).error, /CI/);
  assert.match(plan({}, ["repos/o/r", "out"]).error, /GH_TOKEN/);
  assert.match(plan(ENV, []).error, /usage/);
});

test("the scrub keeps the rest of a one-line JSON body", () => {
  const body = `{"message":"Must have authorization for this org","documentation_url":"https://docs.github.com/x","token":"Bearer abc.def"}`;
  const out = scrub(body, "secret-value-1");
  const parsed = JSON.parse(out);
  assert.equal(parsed.message, "Must have authorization for this org");
  assert.equal(parsed.documentation_url, "https://docs.github.com/x");
  assert.equal(parsed.token, "[removed]");
  const f = buildFixture({ status: 403, headers: new Map(), body, token: "t0k", date: "d", path: "p" });
  assert.equal(f.body.documentation_url, "https://docs.github.com/x");
});
