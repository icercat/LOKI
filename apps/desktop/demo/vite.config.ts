import { existsSync } from "node:fs";
import { resolve } from "node:path";
import react from "@vitejs/plugin-react";
import { defineConfig, type Plugin } from "vite";

const here = import.meta.dirname;
const pages = ["index", "app", "avatar", "quick"].filter(
  (page) => page !== "quick" || existsSync(`${here}/../src/quick/main.tsx`),
);

/** The dev server serves only its root, so it needs the full path. */
const fromSources = (): Plugin => ({
  name: "from-sources",
  apply: "serve",
  transformIndexHtml: {
    order: "pre",
    handler: (html) => html.replace('"../src/', `"/@fs${resolve(here, "../src")}/`),
  },
});

/** The real front end with a pretend computer around it. */
export default defineConfig({
  root: here,
  base: "./",
  plugins: [react(), fromSources()],
  clearScreen: false,
  server: { port: 1430, strictPort: true, fs: { allow: [".."] } },
  build: {
    target: "es2022",
    outDir: "../dist-demo",
    emptyOutDir: true,
    modulePreload: false,
    rollupOptions: { input: pages.map((page) => `${here}/${page}.html`) },
  },
});
