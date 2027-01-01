import { defineConfig } from 'vite';

// A static page without a product behind it, so it does not use `appConfig`.
export default defineConfig({
  // GitHub Pages serves it below the name of the repository.
  base: './',
  build: {
    assetsInlineLimit: 0,
    modulePreload: { polyfill: false },
    rollupOptions: { input: ['index.html', 'privacy.html', 'terms.html'] },
  },
  server: { port: 5180 },
});
