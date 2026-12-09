// Tauri nu are un server Node.js, deci nu putem face randare pe server (SSR).
// adapter-static generează o aplicație SPA, cu index.html drept fallback.
import adapter from "@sveltejs/adapter-static";
import { vitePreprocess } from "@sveltejs/vite-plugin-svelte";

/** @type {import('@sveltejs/kit').Config} */
const config = {
  preprocess: vitePreprocess(),
  kit: {
    adapter: adapter({ fallback: "index.html" }),
  },
};

export default config;
