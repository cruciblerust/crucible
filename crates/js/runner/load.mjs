// Loads test files as the project builds them, one loader per process.
//
// With the project's own Vite (resolved from its root), through one Vite
// server on the project's config, kept for every file the process runs: its
// plugins apply (`@vitejs/plugin-vue` compiles a `.vue` file, an alias
// resolves, TypeScript is transformed), and a module it transformed once is
// not transformed again. Each file gets a module runner of its own, so its
// project modules are evaluated fresh. Without Vite, through Node, which
// strips TypeScript's types itself; each file's project modules (under the
// root, outside node_modules) resolve to a URL of that file's own
// generation, so they are evaluated fresh too. Either way a package under
// node_modules is evaluated once per process, and the `vitest` import is
// answered by the runner's own API (./api.mjs).
import { createRequire, registerHooks } from 'node:module';
import { readFileSync } from 'node:fs';
import { join, resolve, sep } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { compileMarkdown } from './markdown.mjs';

const API = fileURLToPath(new URL('./api.mjs', import.meta.url));
const API_URL = pathToFileURL(API).href;

/** The project's own Vite, or null when it has none. */
async function projectVite(root) {
  try {
    const at = createRequire(join(root, 'package.json')).resolve('vite');
    return await import(pathToFileURL(at).href);
  } catch {
    return null;
  }
}

/**
 * The loader for `root`: `load(file)` imports one test file (relative to the
 * root) in a module graph of its own; `close()` ends the loader.
 * @returns {Promise<{ via: string, load: (file: string) => Promise<void>, close: () => Promise<void> }>}
 */
export async function loader(root) {
  const vite = await projectVite(root);
  return vite === null ? nodeLoader(root) : viteLoader(root, vite);
}

/** TypeScript's rule: `./x.js` names `./x.ts` when only that is there (`.mjs` `.mts`, `.cjs` `.cts`). */
const TS_FOR = { '.js': ['.ts', '.tsx'], '.mjs': ['.mts'], '.cjs': ['.cts'] };

function resolveTs(specifier, context, next) {
  try {
    return next(specifier, context);
  } catch (e) {
    const ext = /\.[mc]?js$/.exec(specifier)?.[0];
    if (e?.code !== 'ERR_MODULE_NOT_FOUND' || !ext || !(specifier.startsWith('.') || specifier.startsWith('/'))) throw e;
    for (const ts of TS_FOR[ext]) {
      try {
        return next(specifier.slice(0, -ext.length) + ts, context);
      } catch {}
    }
    throw e;
  }
}

function nodeLoader(root) {
  const project = pathToFileURL(root.endsWith(sep) ? root : root + sep).href;
  let generation = 0;
  registerHooks({
    resolve(specifier, context, next) {
      if (specifier === 'vitest' || specifier === 'crucible') return { url: API_URL, shortCircuit: true };
      const resolved = resolveTs(specifier, context, next);
      const url = resolved.url;
      if (url.startsWith(project) && !url.includes('/node_modules/') && !url.includes('?')) {
        return { ...resolved, url: `${url}?crucible=${generation}` };
      }
      return resolved;
    },
    load(url, context, nextLoad) {
      if (url.startsWith(project)) {
        const clean = url.split('?')[0];
        if (clean.endsWith('.crucible.md')) {
          const path = fileURLToPath(clean);
          return { format: 'module', source: compileMarkdown(readFileSync(path, 'utf8')), shortCircuit: true };
        }
      }
      return nextLoad(url, context);
    },
  });
  return {
    via: 'node',
    load: async (file) => {
      generation++;
      await import(`${pathToFileURL(resolve(root, file)).href}?crucible=${generation}`);
    },
    close: async () => {},
  };
}

async function viteLoader(root, vite) {
  const server = await vite.createServer({
    root,
    appType: 'custom',
    logLevel: 'error',
    clearScreen: false,
    server: { middlewareMode: true, hmr: false, ws: false, watch: null },
    optimizeDeps: { noDiscovery: true, include: [] },
    resolve: { alias: [{ find: /^(?:vitest|crucible)$/, replacement: API }] },
    plugins: [
      {
        name: 'crucible-markdown',
        enforce: 'pre',
        load(id) {
          const clean = id.split('?')[0];
          if (clean.endsWith('.crucible.md')) return compileMarkdown(readFileSync(clean, 'utf8'));
        },
      },
    ],
  });
  const via = `vite ${vite.version}`;
  if (typeof vite.createServerModuleRunner !== 'function') {
    // Before Vite 6: the server's own SSR loader, its module graph cleared per file.
    return {
      via,
      load: async (file) => {
        server.moduleGraph.invalidateAll();
        await server.ssrLoadModule(resolve(root, file));
      },
      close: () => server.close(),
    };
  }
  let runner = null;
  return {
    via,
    load: async (file) => {
      if (runner !== null) await runner.close();
      runner = vite.createServerModuleRunner(server.environments.ssr, { hmr: false });
      await runner.import(resolve(root, file));
    },
    close: async () => {
      if (runner !== null) await runner.close();
      await server.close();
    },
  };
}
