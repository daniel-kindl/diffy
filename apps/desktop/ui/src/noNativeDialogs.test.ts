import { readdirSync, readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

// The dialog plugin of Rust (Q87) replaces `alert` and `confirm` in the page with
// calls that the window may not make, and `confirm` then gives a Promise, which
// is true. So the page must not call them: it uses its own dialogs.
describe("native dialogs", () => {
  it("the page code calls no alert, confirm or prompt", () => {
    const dir = new URL(".", import.meta.url);
    const sources = readdirSync(dir).filter((f) => f.endsWith(".ts") && !f.includes(".test."));
    expect(sources.length).toBeGreaterThan(10);
    const found = sources.filter((f) =>
      /\b(alert|confirm|prompt)\s*\(/.test(readFileSync(new URL(f, dir), "utf8")),
    );
    expect(found).toEqual([]);
  });
});
