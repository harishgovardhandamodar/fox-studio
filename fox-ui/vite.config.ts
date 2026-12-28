import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// fox-ui dev server (Tauri devUrl). Production: built to dist/ and either
// embedded by Tauri or served by fox-agentd on 127.0.0.1:5170.
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: { port: 5173, strictPort: true },
  build: { target: "es2021" },
});
