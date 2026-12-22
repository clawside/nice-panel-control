import { defineConfig } from "vite";

// Configuración de Vite para Tauri 2.
// - Puerto fijo 1420 (el que usa `tauri.conf.json → build.devUrl`).
// - No limpiar la pantalla para ver errores de Rust.
export default defineConfig({
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: "127.0.0.1",
  },
  build: {
    target: "es2022",
    minify: "esbuild",
    sourcemap: false,
  },
});
