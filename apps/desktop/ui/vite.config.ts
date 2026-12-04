import { defineConfig } from "vite";

import { monacoDompurify } from "./src/monacoDompurify.ts";

export default defineConfig({
  plugins: [monacoDompurify()],
  build: { target: "es2022", sourcemap: false },
  test: { include: ["src/**/*.test.ts"] },
});
