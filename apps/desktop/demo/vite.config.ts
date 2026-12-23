import { existsSync, readFileSync } from "node:fs";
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

const FONT = /@fontsource-variable\/[\w-]+(?=\/index\.css)/g;

/** The app carries over two hundred font files; the replica loads the same ones from a CDN. */
const fontsFromCdn = (): Plugin => {
  const source = resolve(here, "../src/styles/fonts.ts");
  const links = (readFileSync(source, "utf8").match(FONT) ?? []).map((name) => {
    const { version } = JSON.parse(readFileSync(`${here}/../node_modules/${name}/package.json`, "utf8"));
    const href = `https://cdn.jsdelivr.net/npm/${name}@${version}/index.css`;
    return { tag: "link", attrs: { rel: "stylesheet", href }, injectTo: "head" as const };
  });
  return {
    name: "fonts-from-cdn",
    apply: "build",
    enforce: "pre",
    load: (id) => (id === source ? "" : null),
    transformIndexHtml: (_, { filename }) => (filename.endsWith("index.html") ? [] : links),
  };
};

/** The real front end with a pretend computer around it. */
export default defineConfig({
  root: here,
  base: "./",
  plugins: [react(), fromSources(), fontsFromCdn()],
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
