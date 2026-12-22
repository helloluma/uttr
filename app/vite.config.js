import { fileURLToPath } from 'node:url';
import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

export default defineConfig({
  root: 'ui',
  plugins: [react()],
  build: {
    outDir: '../dist',
    emptyOutDir: true,
    rollupOptions: { input: ['pill', 'main'].map((page) => fileURLToPath(new URL(`./ui/${page}.html`, import.meta.url))) },
  },
});
