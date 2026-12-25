import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: {
    // Tauri ждёт интерфейс именно на этом порту.
    port: 5173,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**", "**/crates/**", "**/target/**"] },
  },
  build: {
    target: "es2023",
    // Политика безопасности окна разрешает только отдельные файлы, без data:.
    assetsInlineLimit: 0,
  },
  test: { environment: "jsdom", include: ["src/**/*.test.tsx"] },
});
