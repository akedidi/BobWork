import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// @ts-expect-error process is a nodejs global
const host = process.env.TAURI_DEV_HOST;

const supportedAgents = ['bob', 'ica', 'ollama', 'custom'] as const;
const rawAgentSupport = (process.env.BOB_WORK_AGENT_SUPPORT || process.env.VITE_BOB_AGENT_SUPPORT || 'all').trim().toLowerCase();
const configuredAgents = rawAgentSupport === 'all'
  ? [...supportedAgents]
  : rawAgentSupport.split(',').map(value => value.trim()).filter(Boolean);
const invalidAgents = configuredAgents.filter(value => !supportedAgents.includes(value as typeof supportedAgents[number]));
if (configuredAgents.length === 0 || invalidAgents.length > 0) {
  throw new Error(`BOB_WORK_AGENT_SUPPORT must be "all" or a comma-separated subset of ${supportedAgents.join(', ')}; invalid: ${invalidAgents.join(', ') || '(empty)'}`);
}
const agentSupport = rawAgentSupport === 'all' ? 'all' : [...new Set(configuredAgents)].join(',');

// https://vite.dev/config/
export default defineConfig(async () => ({
  plugins: [react()],
  define: {
    'import.meta.env.VITE_BOB_AGENT_SUPPORT': JSON.stringify(agentSupport),
  },
  test: {
    globals: true,
    environment: 'jsdom',
    setupFiles: ['./src/test-setup.ts'],
    // The updater check is a standalone Node assertion script invoked by
    // `pnpm verify:updater`; it is not a Vitest suite.
    exclude: ['**/node_modules/**', '**/src-tauri/**', '**/scripts/updater-endpoint.test.mjs'],
    coverage: {
      provider: 'v8',
      reporter: ['text', 'json-summary', 'html'],
      reportsDirectory: './coverage',
      thresholds: {
        statements: 45,
        branches: 40,
        functions: 35,
        lines: 50,
        'src/lib/{activeTasks,builtinCatalog,chromeSnapshot,errorMessage,localFilePaths,pluginBuilder,scheduleDisplay}.ts': {
          statements: 80,
          branches: 60,
          functions: 75,
          lines: 85,
        },
        'src/stores/appStore.ts': {
          statements: 30,
          branches: 18,
          functions: 28,
          lines: 34,
        },
      },
    },
  },

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  build: {
    rollupOptions: {
      output: {
        manualChunks(id) {
          if (id.includes('/echarts-gl@')) return 'runtime-echarts-gl'
          if (id.includes('/echarts@') || id.includes('/zrender@')) return 'runtime-echarts'
          if (id.includes('/plotly.js-basic-dist-min@')) return 'runtime-plotly-basic'
          if (id.includes('/plotly.js-gl3d-dist-min@')) return 'runtime-plotly-gl3d'
          if (id.includes('/three@')) return 'runtime-three'
          return undefined
        },
      },
    },
  },
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      // 3. tell Vite to ignore watching `src-tauri`
      ignored: ["**/src-tauri/**"],
    },
  },
}));
