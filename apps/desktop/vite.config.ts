import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: { port: 1420, strictPort: true, watch: { ignored: ["**/src-tauri/**"] } },
  build: { target: "es2022", rollupOptions: { input: ["index.html", "avatar.html", "quick.html", "uninstall.html"] } },
  test: { environment: "happy-dom" },
});
