import react from '@vitejs/plugin-react';
import { fileURLToPath } from 'node:url';
import { defineConfig, loadEnv } from 'vite';

const repository = fileURLToPath(new URL('..', import.meta.url));

/** The config of one app. `address` names the variable in `.env` that says where its product listens. */
export function appConfig({ address, port }: { address: string; port: number }) {
  return defineConfig(({ mode }) => {
    const listen = loadEnv(mode, repository, '')[address];
    const target = listen && `http://${listen.replace('0.0.0.0', '127.0.0.1')}`;
    return {
      plugins: [react()],
      // Addresses of files in the build are relative. The server puts the path of the product
      // before those in `index.html`, so one build works under any path.
      base: './',
      build: {
        // The server only allows files from itself, so nothing may be inlined as a data URL or a script.
        assetsInlineLimit: 0,
        modulePreload: { polyfill: false },
      },
      server: {
        port,
        // Keeps the Host header of the dev server, so that it matches the Origin header.
        proxy: target ? { '/v1': { target, changeOrigin: false } } : undefined,
      },
    };
  });
}
