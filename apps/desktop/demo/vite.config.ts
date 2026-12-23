import { existsSync } from "node:fs";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

const here = import.meta.dirname;
const pages = ["index", "app", "avatar", "quick"].filter(
  (page) => page !== "quick" || existsSync(`${here}/../src/quick/main.tsx`),
);

/** The real front end with a pretend computer around it. */
export default defineConfig({
  root: here,
  base: "./",
  plugins: [react()],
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
