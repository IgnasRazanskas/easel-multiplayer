import { resolve } from 'node:path';
import { defineConfig } from 'vitest/config';

export default defineConfig({
  // As scripts of a game import this package.
  resolve: { alias: { 'easel-net': resolve(import.meta.dirname, 'index.js') } },
});
