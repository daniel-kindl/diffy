import type { Plugin } from "vite";

// monaco-editor 0.58.0 carries its own copy of DOMPurify 3.4.17 and loads it
// by a relative path, so an npm override of `dompurify` does not reach it.
// This plugin sends that import to the installed `dompurify` package, which
// package.json pins past GHSA-hrxw-jjj6-2g2j and GHSA-qm7q-q8h9-jg8q (#431).
// Remove it when a monaco-editor release carries DOMPurify 3.5.0 or later.
const COPY = "./dompurify/dompurify.js";
const IMPORTER = /[\\/]monaco-editor[\\/]esm[\\/]vs[\\/]base[\\/]browser[\\/]domSanitize\.js$/;

export function monacoDompurify(): Plugin {
  return {
    name: "diffy:monaco-dompurify",
    enforce: "pre",
    async resolveId(source, importer) {
      if (source !== COPY || importer === undefined || !IMPORTER.test(importer)) {
        return null;
      }
      const resolved = await this.resolve("dompurify", importer, { skipSelf: true });
      if (resolved === null) {
        throw new Error("diffy:monaco-dompurify: the dompurify package is not installed");
      }
      return resolved;
    },
  };
}
