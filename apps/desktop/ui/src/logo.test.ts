import { readFileSync } from "node:fs";
import { expect, it } from "vitest";

// The logo is in two files, because the page can show no file from outside its folder.
const shapes = (file: string): string[] => {
  const text = readFileSync(new URL(file, import.meta.url), "utf8");
  const from = text.indexOf('viewBox="0 0 100 100"');
  return text.slice(from, text.indexOf("</svg>", from)).match(/<(rect|path) [^>]+>/g) ?? [];
};

it("shows the logo of the app icon on the About page", () => {
  expect(shapes("../../icons-src/diffy.svg")).toHaveLength(4);
  expect(shapes("../index.html")).toEqual(shapes("../../icons-src/diffy.svg"));
});
