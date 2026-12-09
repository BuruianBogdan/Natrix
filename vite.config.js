import { defineConfig } from "vite";
import { sveltekit } from "@sveltejs/kit/vite";
// @ts-expect-error fără pachetul @types/node, TypeScript nu cunoaște modulul
import process from "node:process";

// Setat de Tauri când rulăm pe un dispozitiv mobil în rețea.
const host = process.env.TAURI_DEV_HOST;

export default defineConfig(() => ({
  plugins: [sveltekit()],

  // Nu ștergem ecranul, ca să rămână vizibile erorile de compilare Rust.
  clearScreen: false,
  server: {
    // Tauri așteaptă frontend-ul pe un port fix (vezi tauri.conf.json).
    port: 1420,
    strictPort: true,
    host: host || "127.0.0.1",
    hmr: host ? { protocol: "ws", host, port: 1421 } : undefined,
    // Codul Rust îl urmărește Tauri, nu Vite.
    watch: { ignored: ["**/src-tauri/**"] },
  },
}));
