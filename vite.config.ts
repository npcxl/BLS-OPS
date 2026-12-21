import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

// base 必须是绝对根路径：站点有 /en/、/ai-ops/ 这类子目录页面，
// 用 "./" 时子页面会去请求 /en/assets/xxx.css，样式和脚本全部 404。
export default defineConfig({
  base: "/",
  plugins: [react(), tailwindcss()],
  build: {
    outDir: "dist",
    // 发布目录里只有本项目的产物；沙箱环境的安全删除会拦住清空步骤，这里改为覆盖写入。
    emptyOutDir: false,
    sourcemap: false,
    copyPublicDir: false,
  },
  server: {
    port: 8080,
    host: true,
  },
});
