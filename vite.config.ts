import { configDefaults, defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import { fileURLToPath } from "node:url";

const host = process.env.TAURI_DEV_HOST;

// https://vite.dev/config/
export default defineConfig(async () => ({
  plugins: [react(), tailwindcss()],

  resolve: {
    alias: {
      "@": fileURLToPath(new URL("./src", import.meta.url)),
    },
  },

  build: {
    sourcemap: false,
    rollupOptions: {
      input: {
        main: fileURLToPath(new URL("./index.html", import.meta.url)),
        desktopNotification: fileURLToPath(new URL("./desktop-notification.html", import.meta.url)),
        desktopMenu: fileURLToPath(new URL("./desktop-menu.html", import.meta.url)),
      },
    },
  },

  test: {
    environment: "happy-dom",
    exclude: [...configDefaults.exclude, "**/.worktrees/**"],
    maxWorkers: 2,
    // 剪贴板在测试环境没有 Tauri IPC 后端，统一替身（见文件内说明）。
    setupFiles: ["./src/test/setup-clipboard.ts"],
    // 全量并行跑 235 个测试文件时，重型 ExtremeCoreView 集成用例偶发超过默认 5s。
    testTimeout: 15_000,
  },

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 4200,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      // 3. tell Vite to ignore watching `src-tauri`
      ignored: ["**/src-tauri/**"],
    },
  },
}));
