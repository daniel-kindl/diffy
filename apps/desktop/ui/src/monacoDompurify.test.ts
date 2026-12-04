import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { build, type Rolldown } from "vite";

import { monacoDompurify } from "./monacoDompurify";

const ui = fileURLToPath(new URL("..", import.meta.url));

function installedVersion(): string {
  const path = fileURLToPath(new URL("../node_modules/dompurify/package.json", import.meta.url));
  return (JSON.parse(readFileSync(path, "utf8")) as { version: string }).version;
}

// Builds Monaco's sanitizer module the way the app build does, and returns
// the version of each DOMPurify copy in the output.
async function bundledVersions(): Promise<string[]> {
  const result = await build({
    configFile: false,
    root: ui,
    logLevel: "silent",
    plugins: [monacoDompurify()],
    build: {
      write: false,
      minify: false,
      lib: {
        entry: `${ui}node_modules/monaco-editor/esm/vs/base/browser/domSanitize.js`,
        formats: ["es"],
        fileName: "out",
      },
    },
  });
  const outputs = (Array.isArray(result) ? result : [result]) as Rolldown.RolldownOutput[];
  const code = outputs
    .flatMap((o) => o.output)
    .map((chunk) => (chunk.type === "chunk" ? chunk.code : ""))
    .join("\n");
  return [...code.matchAll(/@license DOMPurify (\S+)/g)].map((m) => m[1] ?? "");
}

describe("the DOMPurify of Monaco", () => {
  it("is the installed dompurify package, not the copy inside monaco-editor", async () => {
    const versions = await bundledVersions();
    expect(versions.length).toBeGreaterThan(0);
    expect(new Set(versions)).toEqual(new Set([installedVersion()]));
  }, 60_000);
});
