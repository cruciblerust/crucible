// crucible's JavaScript runner: test files, their events on stdout.
//
//   node runner.mjs <rules.json> <root> <file> <filter>
//   node runner.mjs --crucible-worker <rules.json> <root> <filter>
//
// The JavaScript side's counterpart of crates/php/runner/runner.php, and the
// same stream: suite:start, then per test test:start, test:output when it
// printed, test:finish (id, outcome, duration, assertions, message), then
// suite:finish (counts, left_out). A test's id is
// `<file>::<describe > ... > name>`, as the PHP side's.
//
// With a file, it runs that file and exits, as the PHP runner does: 2 when
// the file cannot be read or loaded, or an afterAll throws; otherwise 0,
// whatever its tests came to, since their outcomes carry the verdict. As a worker (crates/js/PROTOCOL.md) it reads
// one file a line on stdin, runs each in the same process (one loader, one
// Vite server, each file a module graph of its own), writes
// `{"worker":"ready"}` once its loader is up, and after each file writes
// `{"worker":"done","file":...,"code":...,"stderr":...}`, the code the file
// would have exited with; it exits 0 when stdin ends.
import { readFileSync, realpathSync, writeSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, resolve, sep } from 'node:path';
import { createInterface } from 'node:readline';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { format } from 'node:util';
import { _beginFile, _endFile, _installGlobals, _metaObject, _reset, _setMeta, _setTimeout, _state, DEFAULT_TIMEOUT, vi } from './api.mjs';
import { Events } from './events.mjs';
import { coverage } from './coverage.mjs';
import { loader } from './load.mjs';
import { readConfig } from './config.mjs';
import { setAliasConfig, setImporter } from './mocks.mjs';

const WORKER = '--crucible-worker';
const args = process.argv.slice(2);
const worker = args[0] === WORKER;
if (args.length !== 4) {
  process.stderr.write(`usage: node runner.mjs <rules.json> <root> <file> <filter>\n       node runner.mjs ${WORKER} <rules.json> <root> <filter>\n`);
  process.exit(2);
}
const [rulesFile, rootArg, onlyFile, filterText] = worker ? [args[1], args[2], null, args[3]] : args;
// Vite and macOS resolve a temp/symlinked root to its real path; one canonical
// root keeps module ids, aliases and mock registry keys on the same path.
const root = (() => {
  try {
    return realpathSync(rootArg);
  } catch {
    return rootArg;
  }
})();

const realStderr = process.stderr.write.bind(process.stderr);
const realExit = process.exit.bind(process);
// Runner timeouts always use the real clock, even inside a test's fake timers.
const realSetTimeout = globalThis.setTimeout;
const realClearTimeout = globalThis.clearTimeout;

// stdout carries events (and a worker's done lines) alone. A test's prints go
// to its buffer; anything printed outside a test (a Vite warning, a module's
// top level) is the file's stderr: written through by a single file, kept for
// its done line by a worker.
/** @type {string[] | null} */
let captured = null;
/** @type {string[] | null} */
let fileStderr = null;
const toStderr = (text) => {
  if (fileStderr !== null) fileStderr.push(text);
  else realStderr(text);
};
const sink = (text) => {
  if (captured !== null) captured.push(text);
  else toStderr(text);
};
const asText = (chunk, encoding) => (typeof chunk === 'string' ? chunk : Buffer.from(chunk).toString(typeof encoding === 'string' ? encoding : 'utf8'));
const redirect = (to) => (chunk, encoding, cb) => {
  to(asText(chunk, encoding));
  if (typeof encoding === 'function') encoding();
  else if (typeof cb === 'function') cb();
  return true;
};
process.stdout.write = redirect(sink);
// A test's own stderr writes are its output as well.
process.stderr.write = redirect(sink);
for (const level of ['log', 'info', 'warn', 'error', 'debug', 'trace']) {
  console[level] = (...values) => sink(`${format(...values)}\n`);
}
// A test that exits the process errors; the worker goes on.
process.exit = (code) => {
  throw new Error(`process.exit(${code ?? ''}) was called`);
};

let rules;
let events;
try {
  rules = JSON.parse(readFileSync(rulesFile, 'utf8'));
  events = new Events(1, rules);
  process.chdir(rootArg);
} catch (e) {
  realStderr(`crucible runner: ${e.message}\n`);
  realExit(2);
}
// The runner's own frames are left out of a test's message, wherever it is installed.
const HERE = dirname(fileURLToPath(import.meta.url));

/** `--filter` as the PHP side reads it: a delimited pattern is a regular expression; anything else a case-insensitive part of the id, `*` any run. */
function filterOf(text) {
  if (text === '') return null;
  const delimited = /^([^\w\s\\])(.*)\1([a-z]*)$/s.exec(text);
  if (delimited) {
    try {
      return new RegExp(delimited[2], delimited[3].replace(/[^dgimsuvy]/g, ''));
    } catch {}
  }
  return new RegExp(text.split('*').map((p) => p.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')).join('.*'), 'i');
}
const filter = filterOf(filterText);
const excluded = (process.env.CRUCIBLE_EXCLUDE_FILTER ?? '').split('\u001f').filter((text) => text !== '').map(filterOf);

// Frontmatter context per file (CRUCIBLE_JS_META_FILE, JSON object keyed by file).
let metaByFile = {};
try {
  const metaFile = process.env.CRUCIBLE_JS_META_FILE;
  if (metaFile) metaByFile = JSON.parse(readFileSync(metaFile, 'utf8')) ?? {};
} catch {
  metaByFile = {};
}

// A rejection nobody handled, or an exception thrown outside the test's own
// stack, while a test runs: that test errors, never passes quietly.
/** @type {unknown[] | null} */
let stray = null;
const strayHappened = (e) => {
  if (stray !== null) stray.push(e);
  else toStderr(`crucible runner: outside any test: ${describeError(e)}\n`);
};
process.on('unhandledRejection', strayHappened);
process.on('uncaughtException', strayHappened);

/** A frame names a project file by its path from the root, without the runner's per-file query. */
const ROOT_URL = pathToFileURL(root.endsWith(sep) ? root : root + sep).href;
const tidy = (frames) => frames.replaceAll(ROOT_URL, '').replaceAll(root.endsWith(sep) ? root : root + sep, '').replace(/\?crucible=\d+/g, '');

function describeError(e) {
  if (!(e instanceof Error)) return format('%o', e);
  const frames = (e.stack ?? '').split('\n').slice(1).filter((l) => !l.includes(HERE) && !l.includes('node:internal')).slice(0, 5).join('\n');
  return `${e.name}: ${e.message}${frames ? `\n${tidy(frames)}` : ''}`;
}

/** An outcome and its message for what a test threw. */
function judge(e) {
  if (e?.name === 'AssertionFailed') return ['fail', e.message];
  return ['error', describeError(e)];
}

function withTimeout(promise, ms) {
  let timer;
  return Promise.race([
    promise,
    new Promise((_, reject) => {
      timer = realSetTimeout(() => reject(new Error(`timed out after ${ms} ms`)), ms);
    }),
  ]).finally(() => realClearTimeout(timer));
}

const run = async (fn, ms) => {
  const r = fn();
  if (r && typeof r.then === 'function') return await withTimeout(r, ms);
  return r;
};

const state = _state();

function eachHooks(suite, which) {
  const chain = [];
  for (let s = suite; s !== null; s = s.parent) chain.unshift(s);
  const hooks = chain.flatMap((s) => s.hooks[which]);
  return which === 'afterEach' ? hooks.reverse() : hooks;
}

function onlyAllows(item) {
  if (!state.only) return true;
  for (let s = item; s !== null; s = s.parent) if (s.mode === 'only') return true;
  return false;
}

function inShard(id) {
  const shard = process.env.CRUCIBLE_SHARD;
  if (!shard) return true;
  const match = /^([1-9]\d*)\/([1-9]\d*)$/.exec(shard);
  if (!match || Number(match[1]) > Number(match[2])) {
    throw new Error('invalid CRUCIBLE_SHARD');
  }
  let hash = 0x811c9dc5;
  for (const byte of Buffer.from(id, 'utf8')) hash = Math.imul(hash ^ byte, 0x01000193) >>> 0;
  return hash % Number(match[2]) === Number(match[1]) - 1;
}

function hasRunnable(s) {
  return s.items.some((i) => (i.kind === 'test' ? i.mode !== 'skip' && i.mode !== 'todo' && onlyAllows(i) : i.mode !== 'skip' && i.mode !== 'todo' && hasRunnable(i)));
}

/** What one file's run came to. */
class FileRun {
  counts = {};
  leftOut = 0;
  afterAllFailed = null;
  stopped = false;

  constructor(file) {
    this.file = file;
  }

  /** Runs a test, its hooks around it, and writes its events. */
  async test(t, names, inherited, suiteError) {
    const id = `${this.file}::${[...names, t.name].join(' > ')}`;
    if ((filter !== null && !filter.test(id)) || excluded.some((pattern) => pattern.test(id))) {
      this.leftOut++;
      return;
    }
    if (!inShard(id)) {
      this.leftOut++;
      return;
    }
    events.emit('test:start', { id });
    const repeat = Math.max(1, Number.parseInt(process.env.CRUCIBLE_REPEAT ?? '1', 10) || 1);
    const retries = Math.max(0, Number.parseInt(process.env.CRUCIBLE_RETRIES ?? '0', 10) || 0);
    const started = process.hrtime.bigint();
    let outcome = 'pass';
    let message = null;
    let assertions = 0;
    let output = '';
    let flaky = false;
    for (let iteration = 0; iteration < repeat; iteration++) {
      let iterationOutcome = 'pass';
      for (let attempt = 0; attempt <= retries; attempt++) {
        const result = await this.attempt(t, names, inherited, suiteError, id);
        assertions += result.assertions;
        output += result.output;
        if (result.outcome === 'pass') {
          if (attempt > 0) flaky = true;
          iterationOutcome = 'pass';
          if (outcome === 'pass') message = null;
          break;
        }
        iterationOutcome = result.outcome;
        message = result.message;
        if (result.outcome === 'skip' || result.outcome === 'incomplete') break;
      }
      if (iterationOutcome !== 'pass') outcome = iterationOutcome;
    }
    if (output !== '') events.emit('test:output', { id, output });
    const finish = {
      id,
      outcome,
      duration: Number(process.hrtime.bigint() - started) / 1e9,
      assertions,
      flaky,
    };
    if (message !== null && message !== '') finish.message = message;
    events.emit('test:finish', finish);
    this.counts[outcome] = (this.counts[outcome] ?? 0) + 1;
    if (process.env.CRUCIBLE_STOP_ON_FAILURE === '1' && ['fail', 'error', 'risky'].includes(outcome)) {
      this.stopped = true;
    }
  }

  /** One isolated attempt, with coverage and captured output. */
  async attempt(t, names, inherited, suiteError, id) {
    await cov?.take('');
    state.assertions = 0;
    captured = [];
    stray = [];
    if (config.clearMocks) vi.clearAllMocks();
    if (config.resetMocks) vi.resetAllMocks();
    if (config.restoreMocks) vi.restoreAllMocks();
    if (config.unstubGlobals) vi.unstubAllGlobals();
    let outcome = null;
    let message = null;
    state.currentTest = [...names, t.name].join(' > ');
    const mode = inherited === 'run' ? t.mode : inherited;
    if (mode === 'skip' || !onlyAllows(t)) outcome = 'skip';
    else if (mode === 'todo') [outcome, message] = ['incomplete', 'todo'];
    else if (suiteError !== null) [outcome, message] = ['error', `a beforeAll failed: ${describeError(suiteError)}`];
    else {
      try {
        for (const h of eachHooks(t.parent, 'beforeEach')) await run(() => h(_metaObject()), config.hookTimeout);
        try {
          await run(() => t.fn(_metaObject()), t.timeout);
        } finally {
          for (const h of eachHooks(t.parent, 'afterEach')) await run(() => h(_metaObject()), config.hookTimeout);
        }
        // A rejection left behind settles on a later turn: give it one.
        await new Promise((r) => setImmediate(r));
        if (stray.length > 0) throw stray[0];
        // As the PHP side: a test that asserted nothing is risky.
        outcome = state.assertions === 0 ? 'risky' : 'pass';
        if (outcome === 'risky') message = 'no expectation ran';
      } catch (e) {
        [outcome, message] = judge(e);
      }
    }
    await cov?.take(id);
    const output = captured.join('');
    captured = null;
    stray = null;
    return { outcome, message, assertions: state.assertions, output };
  }

  /** A describe: its beforeAll once before its first test, its afterAll once after its last. */
  async suite(s, names, inherited) {
    const mode = inherited === 'run' ? (s.mode === 'only' ? 'run' : s.mode) : inherited;
    const live = mode === 'run' && hasRunnable(s) && !this.stopped;
    let suiteError = null;
    if (live) {
      try {
        for (const h of s.hooks.beforeAll) await run(() => h(_metaObject()), config.hookTimeout);
      } catch (e) {
        suiteError = e;
      }
    }
    const inner = s.name === '' ? names : [...names, s.name];
    for (const item of s.items) {
      if (this.stopped) break;
      if (item.kind === 'test') await this.test(item, inner, mode, suiteError);
      else await this.suite(item, inner, mode);
    }
    if (live) {
      for (const h of s.hooks.afterAll) {
        try {
          await run(() => h(_metaObject()), config.hookTimeout);
        } catch (e) {
          this.afterAllFailed = e;
        }
      }
    }
  }
}

let config;
try {
  config = readConfig(root);
} catch (e) {
  realStderr(`crucible runner: ${e.message}\n`);
  realExit(2);
}
setAliasConfig(root, config.alias);

async function loadJsdom() {
  try {
    const require = createRequire(resolve(root, 'package.json'));
    const path = require.resolve('jsdom');
    return await import(pathToFileURL(path).href);
  } catch {
    throw new Error('environment jsdom: jsdom is not installed in the project');
  }
}

const DOM_GLOBALS = [
  'window',
  'document',
  'navigator',
  'location',
  'history',
  'HTMLElement',
  'Element',
  'Node',
  'Text',
  'Event',
  'CustomEvent',
  'MouseEvent',
  'KeyboardEvent',
  'MutationObserver',
  'getComputedStyle',
  'requestAnimationFrame',
  'cancelAnimationFrame',
  'localStorage',
  'sessionStorage',
  'DOMParser',
  'XMLSerializer',
  'FormData',
  'Blob',
  'File',
  'URL',
];

async function setupEnvironment() {
  if (config.environment !== 'jsdom') return;
  const { JSDOM } = await loadJsdom();
  const dom = new JSDOM('<!doctype html><html><head></head><body></body></html>', {
    url: 'http://localhost:3000/',
    pretendToBeVisual: true,
  });
  for (const name of DOM_GLOBALS) {
    if (name in dom.window) {
      try {
        Object.defineProperty(globalThis, name, {
          configurable: true,
          writable: true,
          value: dom.window[name],
        });
      } catch {}
    }
  }
  globalThis.window = dom.window;
  globalThis.document = dom.window.document;
}

/** Runs one file through `load`, writes its events; returns the code it comes to. */
async function runFile(load, file) {
  _reset();
  _setTimeout(config.testTimeout);
  if (config.globals) _installGlobals();
  setImporter(pathToFileURL(resolve(root, file)).href);
  _setMeta(metaByFile[file] ?? {});
  _beginFile(file);
  try {
    await setupEnvironment();
    for (const setup of config.setupFiles) {
      const setupPath = resolve(root, setup);
      setImporter(pathToFileURL(setupPath).href);
      await load.load(setupPath);
    }
    setImporter(pathToFileURL(resolve(root, file)).href);
  } catch (e) {
    _endFile();
    toStderr(`crucible runner: ${file} did not load: ${describeError(e)}\n`);
    return 2;
  }
  await cov?.take();
  try {
    await load.load(file);
  } catch (e) {
    _endFile();
    toStderr(`crucible runner: ${file} did not load: ${describeError(e)}\n`);
    return 2;
  }
  const ran = new FileRun(file);
  events.emit('suite:start', { file });
  await ran.suite(state.root, [], 'run');
  _endFile();
  await cov?.take('');
  cov?.write(file);
  events.emit('suite:finish', { file, counts: ran.counts, left_out: ran.leftOut });
  // As the PHP side: a teardown that throws after the last test breaks the file.
  if (ran.afterAllFailed !== null) {
    toStderr(`crucible runner: an afterAll in ${file} threw: ${describeError(ran.afterAllFailed)}\n`);
    return 2;
  }
  return 0;
}

const cov = await coverage(root);
let load;
try {
  load = await loader(root, config);
} catch (e) {
  realStderr(`crucible runner: the loader did not start: ${describeError(e)}\n`);
  realExit(2);
}

if (!worker) {
  const code = await runFile(load, onlyFile);
  await load.close();
  realExit(code);
}

// Started: crucible times a worker's start by this line (PROTOCOL.md).
writeSync(1, `${JSON.stringify({ worker: 'ready', via: load.via })}\n`);
for await (const line of createInterface({ input: process.stdin, crlfDelay: Infinity })) {
  const file = line.trim();
  if (file === '') continue;
  fileStderr = [];
  const code = await runFile(load, file);
  const stderr = fileStderr.join('');
  fileStderr = null;
  // Through the events' own descriptor, so it follows them in order.
  writeSync(1, `${JSON.stringify({ worker: 'done', file, code, stderr })}\n`);
}
await load.close();
realExit(0);
