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
import * as nodeModule from 'node:module';
import { createRequire, registerHooks } from 'node:module';
import { readFileSync } from 'node:fs';
import { isAbsolute, join, resolve, sep } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { compileMarkdown } from './markdown.mjs';
import { actualSpecifier, aliasEntries, applyAliases, decodeVirtual, transformModule, wrapperSource } from './mocks.mjs';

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
export async function loader(root, config = {}) {
  const vite = await projectVite(root);
  return vite === null ? nodeLoader(root, config) : viteLoader(root, vite, config);
}

/** TypeScript's rule: `./x.js` names `./x.ts` when only that is there (`.mjs` `.mts`, `.cjs` `.cts`). */
const TS_FOR = { '.js': ['.ts', '.tsx'], '.mjs': ['.mts'], '.cjs': ['.cts'] };

function resolveTs(specifier, context, next) {
  try {
    return next(specifier, context);
  } catch (e) {
    const ext = /\.[mc]?js$/.exec(specifier)?.[0];
    const addressable = specifier.startsWith('.') || specifier.startsWith('/') || specifier.startsWith('file:');
    if (e?.code !== 'ERR_MODULE_NOT_FOUND' || !ext || !addressable) throw e;
    for (const ts of TS_FOR[ext]) {
      try {
        return next(specifier.slice(0, -ext.length) + ts, context);
      } catch {}
    }
    throw e;
  }
}

/** A filesystem path as the file URL Node's ESM hooks take, on every OS. */
function toFileSpecifier(value) {
  return isAbsolute(value) ? pathToFileURL(value).href : value;
}

function stripTypes(code) {
  if (typeof nodeModule.stripTypeScriptTypes !== 'function') return code;
  const original = process.emitWarning;
  process.emitWarning = (warning, ...rest) => {
    if (String(warning).includes('stripTypeScriptTypes')) return;
    return original.call(process, warning, ...rest);
  };
  try {
    return nodeModule.stripTypeScriptTypes(code, { mode: 'strip' });
  } finally {
    process.emitWarning = original;
  }
}

function nodeLoader(root, config = {}) {
  const project = pathToFileURL(root.endsWith(sep) ? root : root + sep).href;
  const aliases = aliasEntries(config.alias, root);
  const defines = config.define ?? {};
  const virtual = new Map();
  let generation = 0;
  let mockedBare = new Set();
  const generated = (resolved) => {
    const url = resolved.url;
    if (url.startsWith(project) && !url.includes('/node_modules/') && !url.includes('?')) {
      return { ...resolved, url: `${url}?crucible=${generation}` };
    }
    return resolved;
  };
  globalThis.__crucibleImportActual = async (specifier, importerUrl) => await import(actualSpecifier(specifier, importerUrl));
  registerHooks({
    resolve(specifier, context, next) {
      if (specifier === 'vitest' || specifier === 'crucible') return { url: API_URL, shortCircuit: true };
      for (const entry of aliases) {
        if (typeof entry.find === 'string' && (specifier === entry.find || specifier.startsWith(`${entry.find}/`))) {
          specifier = toFileSpecifier(specifier.replace(entry.find, entry.replacement));
          break;
        }
        if (entry.find instanceof RegExp && entry.find.test(specifier)) {
          specifier = toFileSpecifier(specifier.replace(entry.find, entry.replacement));
          break;
        }
      }
      if (specifier.startsWith('crucible-setup:') || specifier.startsWith('crucible-vmock:')) {
        return { url: specifier, shortCircuit: true };
      }
      if (specifier.startsWith('crucible-actual:')) {
        const { payload } = decodeVirtual(specifier);
        const target = toFileSpecifier(applyAliases(payload.specifier, aliases));
        const resolved = resolveTs(target, { ...context, parentURL: payload.importer }, next);
        return generated(resolved);
      }
      return generated(resolveTs(specifier, context, next));
    },
    load(url, context, nextLoad) {
      if (url.startsWith('crucible-setup:')) {
        const source = virtual.get(url);
        if (source !== undefined) return { format: 'module', source, shortCircuit: true };
      }
      if (url.startsWith('crucible-vmock:')) {
        return { format: 'module', source: wrapperSource(decodeVirtual(url).payload), shortCircuit: true };
      }
      if (url.startsWith(project)) {
        const clean = url.split('?')[0];
        if (!clean.includes('/node_modules/')) {
          const path = clean.endsWith('.crucible.md')
            ? null
            : /\.(?:js|mjs|cjs|jsx|ts|mts|cts)$/.test(clean)
              ? fileURLToPath(clean)
              : undefined;
          if (path !== undefined) {
            let source;
            if (path === null) {
              const markdownPath = fileURLToPath(clean);
              source = compileMarkdown(readFileSync(markdownPath, 'utf8'));
            } else {
              source = readFileSync(path, 'utf8');
              if (/\.(?:ts|mts|cts)$/.test(clean)) source = stripTypes(source);
            }
            const fileUrl = pathToFileURL(clean.endsWith('.crucible.md') ? fileURLToPath(clean) : path).href;
            const result = transformModule(
              source,
              fileUrl,
              `n${generation}`,
              aliases,
              defines,
              mockedBare,
            );
            for (const specifier of result.mockedBare ?? []) mockedBare.add(specifier);
            if (result.setupId && result.setupSource) virtual.set(result.setupId, result.setupSource);
            return { format: 'module', source: result.code, shortCircuit: true };
          }
        }
      }
      return nextLoad(url, context);
    },
  });
  return {
    via: 'node',
    load: async (file) => {
      generation++;
      virtual.clear();
      mockedBare = new Set();
      await import(`${pathToFileURL(resolve(root, file)).href}?crucible=${generation}`);
    },
    close: async () => {},
  };
}

async function viteLoader(root, vite, config = {}) {
  const aliases = aliasEntries(config.alias, root);
  const defines = config.define ?? {};
  const virtual = new Map();
  let generation = 0;
  let mockedBare = new Set();
  const rootPrefix = `${root.replaceAll('\\', '/').replace(/\/$/, '')}/`;
  // The mock rewrite of one module's imports: its file path (no query, `/` separated) and code.
  const rewrite = (code, clean) => {
    const result = transformModule(
      code,
      pathToFileURL(clean).href,
      `v${generation}`,
      aliases,
      defines,
      mockedBare,
    );
    for (const specifier of result.mockedBare ?? []) mockedBare.add(specifier);
    if (result.setupId && result.setupSource) {
      virtual.set(
        result.setupId,
        /\.(?:ts|mts|cts|tsx)$/.test(clean) ? stripTypes(result.setupSource) : result.setupSource,
      );
    }
    return result.code === code ? null : { code: result.code, map: null };
  };
  // A project file's path, or null for crucible's own ids, files outside the root, node_modules.
  const projectFile = (id) => {
    if (id.startsWith('crucible-')) return null;
    const clean = id.split('?')[0].replaceAll('\\', '/');
    return clean.startsWith(rootPrefix) && !clean.includes('/node_modules/') ? clean : null;
  };
  // What the mocks rewrite before any plugin: test documents and JavaScript or TypeScript sources.
  const early = (clean) => clean.endsWith('.crucible.md') || /\.(?:js|mjs|cjs|jsx|ts|mts|cts)$/.test(clean);
  // Every other project module (a .vue, .svelte or any file a project's plugin compiles) is
  // rewritten after the project's plugins: by then Vite has made it JavaScript.
  const compiledMocks = {
    name: 'crucible-mocks-compiled',
    enforce: 'post',
    transform(code, id) {
      const clean = projectFile(id);
      return clean === null || early(clean) ? null : rewrite(code, clean);
    },
  };
  const mocks = {
    name: 'crucible-mocks',
    enforce: 'pre',
    async resolveId(id) {
      if (id.startsWith('crucible-setup:') || id.startsWith('crucible-vmock:')) return id;
      if (id.startsWith('crucible-actual:')) {
        const { payload } = decodeVirtual(id);
        const importer = payload.importer.startsWith('file:') ? fileURLToPath(payload.importer) : payload.importer;
        return await this.resolve(payload.specifier, importer, { skipSelf: true });
      }
      return null;
    },
    load(id) {
      if (id.startsWith('crucible-setup:')) return virtual.get(id);
      if (id.startsWith('crucible-vmock:')) return wrapperSource(decodeVirtual(id).payload);
      return null;
    },
    transform(code, id) {
      const clean = projectFile(id);
      return clean === null || !early(clean) ? null : rewrite(code, clean);
    },
  };
  // The Vite config, found as crucible.toml is: `js.viteConfig` names it (from the root; "",
  // none is read); absent, the one beside the crucible.toml read, found by Vite's own names;
  // none there, Vite's own search in the root, as before.
  let configFile;
  if (config.viteConfig === '') configFile = false;
  else if (config.viteConfig) configFile = resolve(root, config.viteConfig);
  else if (config.configDir && resolve(config.configDir) !== resolve(root)) {
    const found = await vite.loadConfigFromFile(
      { command: 'serve', mode: 'development' },
      undefined,
      config.configDir,
      'silent',
    );
    configFile = found?.path;
  }
  const server = await vite.createServer({
    root,
    configFile,
    appType: 'custom',
    logLevel: 'error',
    clearScreen: false,
    server: { middlewareMode: true, hmr: false, ws: false, watch: null },
    optimizeDeps: { noDiscovery: true, include: [] },
    define: config.define ?? undefined,
    resolve: {
      alias: [
        { find: /^(?:vitest|crucible)$/, replacement: API },
        ...aliases,
      ],
    },
    plugins: [
      mocks,
      compiledMocks,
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
  let activeRunner = null;
  globalThis.__crucibleImportActual = async (specifier, importerUrl) => {
    const importer = importerUrl && importerUrl.startsWith('file:') ? fileURLToPath(importerUrl) : importerUrl ?? root;
    const resolved = await server.pluginContainer.resolveId(specifier, importer);
    let id = resolved?.id ?? specifier;
    if (id.startsWith('/@fs/')) id = id.slice(4);
    if (activeRunner) return await activeRunner.import(id);
    if (server.ssrLoadModule) return await server.ssrLoadModule(id);
    throw new Error(`cannot import actual module ${specifier}`);
  };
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
      generation++;
      virtual.clear();
      mockedBare = new Set();
      runner = vite.createServerModuleRunner(server.environments.ssr, { hmr: false });
      activeRunner = runner;
      await runner.import(resolve(root, file));
    },
    close: async () => {
      if (runner !== null) await runner.close();
      await server.close();
    },
  };
}
