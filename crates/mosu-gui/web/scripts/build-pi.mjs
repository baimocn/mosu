import { build } from 'vite';
import { resolve } from 'node:path';
await build({
  configFile: false,
  resolve: {
    alias: [{ find: /^@earendil-works\/pi-ai$/, replacement: resolve('src/lib/piBrowser.ts') }],
  },
  build: {
    lib: {
      entry: 'src/lib/piLoop.ts',
      name: 'MosuPi',
      formats: ['iife'],
      fileName: () => 'kernel.js',
    },
    outDir: '../../mosu-agent/pi',
    emptyOutDir: false,
    copyPublicDir: false,
    target: 'es2022',
  },
});
