import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

// main.ts finds most controls with a lookup that tolerates a missing element
// (`if (swap) …`). A control that a layout change drops from index.html would
// then stop working with no error. So every id that main.ts looks up must be in
// the page (#479).
const main = readFileSync(new URL("./main.ts", import.meta.url), "utf8");
const page = readFileSync(new URL("../index.html", import.meta.url), "utf8");

const looked = [...main.matchAll(/getElementById\(\s*"([\w-]+)"\s*\)/g)].map((m) => m[1] ?? "");
const present = new Set([...page.matchAll(/\bid="([\w-]+)"/g)].map((m) => m[1]));

describe("element ids", () => {
  it("main.ts looks up many ids", () => {
    expect(looked.length).toBeGreaterThan(100);
  });
  it.each([...new Set(looked)])("index.html has #%s", (id) => {
    expect(present.has(id)).toBe(true);
  });
});
