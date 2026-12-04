import { mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { build, optimizeDeps, resolveConfig, type Rolldown } from "vite";

const ui = fileURLToPath(new URL("..", import.meta.url));

function installedVersion(): string {
  const path = fileURLToPath(new URL("../node_modules/dompurify/package.json", import.meta.url));
  return (JSON.parse(readFileSync(path, "utf8")) as { version: string }).version;
}

// Builds Monaco's sanitizer module the way the app build does, and returns
// the version of each DOMPurify copy in the output.
async function bundledVersions(): Promise<string[]> {
  const result = await build({
    // The app config, so the test fails when vite.config.ts loses the plugin.
    configFile: `${ui}vite.config.ts`,
    root: ui,
    logLevel: "silent",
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
  return licensedVersions(code);
}

function licensedVersions(code: string): string[] {
  return [...code.matchAll(/@license DOMPurify (\S+)/g)].map((m) => m[1] ?? "");
}

// Pre-bundles the dependencies the way the dev server (and `tauri dev`) does,
// and returns the version of each DOMPurify copy in the pre-bundle.
async function preBundledVersions(): Promise<string[]> {
  const cacheDir = mkdtempSync(join(tmpdir(), "diffy-deps-"));
  try {
    const config = await resolveConfig(
      { configFile: `${ui}vite.config.ts`, root: ui, logLevel: "silent", cacheDir },
      "serve",
    );
    await optimizeDeps(config, true);
    const deps = join(cacheDir, "deps");
    const code = readdirSync(deps)
      .filter((name) => name.endsWith(".js"))
      .map((name) => readFileSync(join(deps, name), "utf8"))
      .join("\n");
    return licensedVersions(code);
  } finally {
    rmSync(cacheDir, { recursive: true, force: true });
  }
}

describe("the DOMPurify of Monaco", () => {
  it("is the installed dompurify package, not the copy inside monaco-editor", async () => {
    const versions = await bundledVersions();
    expect(versions.length).toBeGreaterThan(0);
    expect(new Set(versions)).toEqual(new Set([installedVersion()]));
  }, 60_000);

  it("is the installed dompurify package in the dev server pre-bundle", async () => {
    const versions = await preBundledVersions();
    expect(versions.length).toBeGreaterThan(0);
    expect(new Set(versions)).toEqual(new Set([installedVersion()]));
  }, 120_000);
});
