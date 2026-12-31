import react from '@vitejs/plugin-react';
import { defineConfig } from 'vitest/config';

export default defineConfig({
  plugins: [react()],
  test: {
    environment: 'jsdom',
    // Bun cannot always start itself as another process on Windows.
    pool: 'threads',
    // Long enough for a busy computer. A test that hangs still fails.
    testTimeout: 20_000,
    include: ['*/src/**/*.test.{ts,tsx}'],
    setupFiles: ['./vitest.setup.ts'],
  },
});
