import tailwindcss from '@tailwindcss/vite';
import { defineConfig, normalizePath } from 'vite';

export default defineConfig({
  plugins: [tailwindcss()],
  build: {
    license: { fileName: 'licenses/frontend.md' },
    rolldownOptions: {
      onLog(level, log, handler) {
        // Zorki renders the entire React app in the browser.
        if (
          level === 'warn' &&
          log.code === 'MODULE_LEVEL_DIRECTIVE' &&
          log.message.includes('directive "use client"') &&
          log.id &&
          /\/node_modules\/(@base-ui\/(react|utils)|lucide-react)\//.test(
            normalizePath(log.id),
          )
        ) {
          return;
        }
        handler(level, log);
      },
      output: {
        codeSplitting: {
          groups: [
            { name: 'react', test: /node_modules\/(react|react-dom)\// },
          ],
        },
      },
    },
  },
});
