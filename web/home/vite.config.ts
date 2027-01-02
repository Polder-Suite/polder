import { defineConfig } from 'vite';
import { documentation } from './documentation';

const pages = documentation(import.meta.dirname);

// A static page without a product behind it, so it does not use `appConfig`.
export default defineConfig({
  // GitHub Pages serves it below the name of the repository.
  base: './',
  plugins: [pages],
  build: {
    assetsInlineLimit: 0,
    modulePreload: { polyfill: false },
    rollupOptions: { input: ['index.html', 'privacy.html', 'terms.html', ...pages.inputs] },
  },
  server: { port: 5180 },
});
