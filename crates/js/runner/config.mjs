// The JavaScript runner's configuration, read directly from the project's
// `crucible.toml`: the `[js]` table, with defaults when a key is absent. The
// worker uses the TOML reader in `./toml.mjs`; the Rust CLI validates the same
// file before starting workers and passes an explicit `--config` path through
// CRUCIBLE_CONFIG_FILE.
import { existsSync, readFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { parseToml } from './toml.mjs';

export function defaultConfig() {
  return {
    setupFiles: [],
    globals: false,
    testTimeout: 5000,
    hookTimeout: 5000,
    environment: 'node',
    include: null,
    exclude: [],
    alias: {},
    define: {},
    clearMocks: false,
    resetMocks: false,
    restoreMocks: false,
    unstubGlobals: false,
    viteConfig: null,
    configDir: null,
  };
}

function list(value, name, file) {
  if (!Array.isArray(value) || value.some((item) => typeof item !== 'string' || item.trim() === '')) {
    throw new Error(`${file}: js.${name} must be a list of non-empty strings`);
  }
  return [...value];
}

function record(value, name, file) {
  if (value === null || typeof value !== 'object' || Array.isArray(value)) {
    throw new Error(`${file}: js.${name} must be a table of strings`);
  }
  const out = {};
  for (const [key, item] of Object.entries(value)) {
    if (typeof item !== 'string') throw new Error(`${file}: js.${name}.${key} must be a string`);
    out[key] = item;
  }
  return out;
}

function bool(value, name, file) {
  if (typeof value !== 'boolean') throw new Error(`${file}: js.${name} must be true or false`);
  return value;
}

function timeout(value, name, file) {
  if (!Number.isInteger(value) || value <= 0) {
    throw new Error(`${file}: js.${name} must be a positive integer`);
  }
  return value;
}

/** Read the `[js]` configuration from the project's TOML, or defaults. */
export function readConfig(root = process.cwd(), explicit = process.env.CRUCIBLE_CONFIG_FILE) {
  const config = defaultConfig();
  let path = null;
  if (explicit !== undefined) {
    if (explicit === '') return config;
    path = explicit;
  } else {
    for (const candidate of ['crucible.toml', 'tests/crucible.toml']) {
      const file = join(root, candidate);
      if (existsSync(file)) {
        path = file;
        break;
      }
    }
  }
  if (path === null) return config;
  // The folder of the crucible.toml read: where a Vite config beside it is looked for.
  config.configDir = dirname(resolve(root, path));
  let data;
  try {
    data = parseToml(readFileSync(path, 'utf8'));
  } catch (error) {
    throw new Error(`could not read ${path}: ${error.message}`);
  }
  const js = data.js;
  if (js === undefined) return config;
  if (js === null || typeof js !== 'object' || Array.isArray(js)) {
    throw new Error(`${path}: js must be a table`);
  }
  return {
    configDir: config.configDir,
    setupFiles: js.setupFiles === undefined ? [] : list(js.setupFiles, 'setupFiles', path),
    globals: js.globals === undefined ? false : bool(js.globals, 'globals', path),
    testTimeout: js.testTimeout === undefined ? 5000 : timeout(js.testTimeout, 'testTimeout', path),
    hookTimeout: js.hookTimeout === undefined ? 5000 : timeout(js.hookTimeout, 'hookTimeout', path),
    environment:
      js.environment === undefined
        ? 'node'
        : typeof js.environment === 'string' && js.environment !== ''
          ? js.environment
          : (() => {
              throw new Error(`${path}: js.environment must be a non-empty string`);
            })(),
    include:
      js.include === undefined || js.include === null ? null : list(js.include, 'include', path),
    exclude: js.exclude === undefined ? [] : list(js.exclude, 'exclude', path),
    alias: js.alias === undefined ? {} : record(js.alias, 'alias', path),
    define: js.define === undefined ? {} : record(js.define, 'define', path),
    clearMocks: js.clearMocks === undefined ? false : bool(js.clearMocks, 'clearMocks', path),
    resetMocks: js.resetMocks === undefined ? false : bool(js.resetMocks, 'resetMocks', path),
    restoreMocks: js.restoreMocks === undefined ? false : bool(js.restoreMocks, 'restoreMocks', path),
    unstubGlobals: js.unstubGlobals === undefined ? false : bool(js.unstubGlobals, 'unstubGlobals', path),
    viteConfig:
      js.viteConfig === undefined
        ? null
        : typeof js.viteConfig === 'string'
          ? js.viteConfig
          : (() => {
              throw new Error(`${path}: js.viteConfig must be a path, or "" for none`);
            })(),
  };
}
