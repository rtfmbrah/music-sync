import { fileURLToPath, URL } from "node:url"
import tailwindcss from "@tailwindcss/vite"
import vue from "@vitejs/plugin-vue"
import { defineConfig } from "vite"

export default defineConfig({
  plugins: [vue(), tailwindcss()],
  resolve: { alias: { "@": fileURLToPath(new URL("./src", import.meta.url)) } },
  // MUSIC_SYNC_API points the dev server at another running service.
  server: { host: "127.0.0.1", proxy: { "/api": { target: process.env.MUSIC_SYNC_API ?? "http://127.0.0.1:17835", changeOrigin: true } } },
})
