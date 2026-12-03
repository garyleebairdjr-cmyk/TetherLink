import { defineConfig } from 'vite'
import { svelte } from '@sveltejs/vite-plugin-svelte'
// The demo fixture lives in ../demo, shared with the Android app.
export default defineConfig({ plugins: [svelte()], clearScreen: false, server: { port: 5183, strictPort: true, fs: { allow: ['..'] } } })
