// The test API a test file imports as `vitest`: describe, it/test, the
// hooks and expect. The runner answers the `vitest` import with this file,
// so a suite written for Vitest runs with no Vitest installed.
//
// The tree lives on globalThis, under a registered symbol: the runner imports
// this file through Node, and a test file loaded through Vite gets a module
// instance of its own; both reach the one tree.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { basename, dirname, join } from 'node:path';
import { inspect } from 'node:util';
import { equals } from './equals.mjs';
import { realNow, sleepReal, vi } from './vi.mjs';

export { vi };

const KEY = Symbol.for('crucible.js.state');
/** @type {{ root: Suite, current: Suite, assertions: number, only: boolean }} */
const state = (globalThis[KEY] ??= (() => {
  const root = newSuite('', null, 'run');
  return {
    root,
    current: root,
    assertions: 0,
    only: false,
    customMatchers: new Map(),
    currentTest: '',
    meta: {},
    snapshotCounters: new Map(),
    snapshots: null,
  };
})());

const snapshotPath = (file) => join(dirname(file), '__snapshots__', `${basename(file)}.snap`);

function loadSnapshots(file) {
  const path = snapshotPath(file);
  const entries = new Map();
  if (existsSync(path)) {
    for (const line of readFileSync(path, 'utf8').split('\n')) {
      const match = /^exports\[("(?:\\.|[^"\\])*")\] = ("(?:\\.|[^"\\])*");$/.exec(line);
      if (match) entries.set(JSON.parse(match[1]), JSON.parse(match[2]));
    }
  }
  return { path, entries, dirty: false };
}

/** Starts a test file's snapshot store (`tests/__snapshots__/<file>.snap`). */
export function _beginFile(file) {
  state.currentTest = '';
  state.snapshotCounters = new Map();
  state.snapshots = loadSnapshots(file);
}

/** Writes the file's snapshot store when a new snapshot was recorded. */
export function _endFile() {
  const snap = state.snapshots;
  if (!snap?.dirty || snap.path === null) return;
  mkdirSync(dirname(snap.path), { recursive: true });
  const lines = ['// Crucible Snapshot v1', ''];
  for (const [key, value] of snap.entries) lines.push(`exports[${JSON.stringify(key)}] = ${JSON.stringify(value)};`);
  writeFileSync(snap.path, `${lines.join('\n')}\n`);
  snap.dirty = false;
}

function snapshotKey() {
  const name = state.currentTest || 'default';
  const n = (state.snapshotCounters.get(name) ?? 0) + 1;
  state.snapshotCounters.set(name, n);
  return `${name} ${n}`;
}

function snapshotValue(value) {
  return inspect(value, { depth: null, breakLength: Infinity, sorted: true, compact: true });
}

function snapshotStore() {
  state.snapshots ??= { path: null, entries: new Map(), dirty: false };
  return state.snapshots;
}

/**
 * @typedef {{ kind: 'suite', name: string, parent: Suite | null, mode: Mode, items: Array<Suite | Test>,
 *   hooks: { beforeAll: Fn[], afterAll: Fn[], beforeEach: Fn[], afterEach: Fn[] } }} Suite
 * @typedef {{ kind: 'test', name: string, parent: Suite, mode: Mode, fn: Fn | undefined, timeout: number }} Test
 * @typedef {'run' | 'skip' | 'todo' | 'only'} Mode
 * @typedef {() => unknown} Fn
 */

function newSuite(name, parent, mode) {
  return { kind: 'suite', name, parent, mode, items: [], hooks: { beforeAll: [], afterAll: [], beforeEach: [], afterEach: [] } };
}

export const DEFAULT_TIMEOUT = 5000;

/** The tree the file declared, for the runner. */
export function _state() {
  return state;
}

/** The merged frontmatter context of the current file. */
export function _setMeta(values) {
  state.meta = values && typeof values === 'object' && !Array.isArray(values) ? values : {};
}

export function _metaObject() {
  return state.meta;
}

/** Read a frontmatter context value (`meta()` returns all of it; dotted keys read nested maps). */
export function meta(key = null, fallback = null) {
  if (key === null) return state.meta;
  let value = state.meta;
  for (const part of String(key).split('.')) {
    if (value == null || typeof value !== 'object' || !(part in value)) return fallback;
    value = value[part];
  }
  return value;
}

globalThis.crucibleMeta = meta;

/** A fresh tree, before the next file of a worker loads. */
export function _reset() {
  state.root = newSuite('', null, 'run');
  state.current = state.root;
  state.assertions = 0;
  state.only = false;
  state.customMatchers.clear();
  state.currentTest = '';
  state.meta = {};
  state.snapshotCounters.clear();
  state.snapshots = null;
  vi._reset();
}

function declareSuite(mode) {
  return (name, fn) => {
    const suite = newSuite(String(name), state.current, mode);
    if (mode === 'only') state.only = true;
    state.current.items.push(suite);
    if (typeof fn !== 'function') return;
    const outer = state.current;
    state.current = suite;
    try {
      const r = fn();
      if (r && typeof r.then === 'function') throw new Error(`describe("${suite.name}") returned a promise: a describe declares its tests synchronously`);
    } finally {
      state.current = outer;
    }
  };
}

function declareTest(mode) {
  return (name, fn, timeout) => {
    if (mode === 'only') state.only = true;
    const t = typeof timeout === 'number' ? timeout : typeof timeout === 'object' && timeout?.timeout ? timeout.timeout : DEFAULT_TIMEOUT;
    state.current.items.push({ kind: 'test', name: String(name), parent: state.current, mode: typeof fn === 'function' ? mode : mode === 'run' ? 'todo' : mode, fn, timeout: t });
  };
}

/** `it.each([...])('name %s', fn)`: one test per row, `%s`/`%d`/`%i`/`%j`/`%o`/`%#` filled from it. */
function each(declare) {
  return (rows) => (name, fn, timeout) => {
    rows.forEach((row, index) => {
      const args = Array.isArray(row) ? row : [row];
      let i = 0;
      const title = String(name).replace(/%[sdijoO#%]/g, (m) => {
        if (m === '%%') return '%';
        if (m === '%#') return String(index);
        const v = args[i++];
        return m === '%j' ? JSON.stringify(v) : m === '%d' || m === '%i' ? String(Number(v)) : typeof v === 'string' ? v : inspect(v, { depth: 2, breakLength: Infinity });
      });
      declare(title, fn === undefined ? undefined : () => fn(...args), timeout);
    });
  };
}

function api(make) {
  const f = make('run');
  f.skip = make('skip');
  f.todo = make('todo');
  f.only = make('only');
  f.skipIf = (cond) => (cond ? make('skip') : make('run'));
  f.runIf = (cond) => (cond ? make('run') : make('skip'));
  f.each = each(make('run'));
  return f;
}

export const describe = api(declareSuite);
export const suite = describe;
export const it = api(declareTest);
export const test = it;

const hook = (which) => (fn) => {
  state.current.hooks[which].push(fn);
};
export const beforeAll = hook('beforeAll');
export const afterAll = hook('afterAll');
export const beforeEach = hook('beforeEach');
export const afterEach = hook('afterEach');

/** A failed expectation: the test fails, where any other throw errors it. */
export class AssertionFailed extends Error {
  constructor(message) {
    super(message);
    this.name = 'AssertionFailed';
  }
}

const show = (v) => inspect(v, { depth: 4, breakLength: 100 });

function getPath(obj, path) {
  const parts = Array.isArray(path) ? path : String(path).replace(/\[(\w+)\]/g, '.$1').split('.').filter(Boolean);
  let cur = obj;
  for (const p of parts) {
    if (cur == null || !(p in Object(cur))) return { found: false };
    cur = cur[p];
  }
  return { found: true, value: cur };
}

function matchesObject(actual, expected) {
  if (typeof expected !== 'object' || expected === null) return equals(actual, expected);
  if (typeof actual !== 'object' || actual === null) return false;
  if (Array.isArray(expected)) return Array.isArray(actual) && actual.length === expected.length && expected.every((e, i) => matchesObject(actual[i], e));
  return Object.keys(expected).every((k) => k in actual && matchesObject(actual[k], expected[k]));
}

/**
 * The matchers: each counts one assertion, and throws AssertionFailed when
 * its claim, turned around by `not`, does not hold.
 */
function matchers(actual, negated) {
  const claim = (pass, message) => {
    state.assertions++;
    if (pass === negated) throw new AssertionFailed(negated ? `expected not: ${message}` : `expected: ${message}`);
  };
  const out = {
    toBe: (e) => claim(Object.is(actual, e), `${show(actual)} to be ${show(e)}`),
    toEqual: (e) => claim(equals(actual, e), `${show(actual)} to equal ${show(e)}`),
    toStrictEqual: (e) => claim(equals(actual, e, true), `${show(actual)} to strictly equal ${show(e)}`),
    toMatchObject: (e) => claim(matchesObject(actual, e), `${show(actual)} to match ${show(e)}`),
    toBeTruthy: () => claim(!!actual, `${show(actual)} to be truthy`),
    toBeFalsy: () => claim(!actual, `${show(actual)} to be falsy`),
    toBeNull: () => claim(actual === null, `${show(actual)} to be null`),
    toBeUndefined: () => claim(actual === undefined, `${show(actual)} to be undefined`),
    toBeDefined: () => claim(actual !== undefined, `${show(actual)} to be defined`),
    toBeNaN: () => claim(Number.isNaN(actual), `${show(actual)} to be NaN`),
    toBeTypeOf: (t) => claim(typeof actual === t, `${show(actual)} to be of type ${t}`),
    toBeInstanceOf: (c) => claim(actual instanceof c, `${show(actual)} to be an instance of ${c?.name}`),
    toBeGreaterThan: (n) => claim(actual > n, `${show(actual)} to be greater than ${show(n)}`),
    toBeGreaterThanOrEqual: (n) => claim(actual >= n, `${show(actual)} to be at least ${show(n)}`),
    toBeLessThan: (n) => claim(actual < n, `${show(actual)} to be less than ${show(n)}`),
    toBeLessThanOrEqual: (n) => claim(actual <= n, `${show(actual)} to be at most ${show(n)}`),
    toBeCloseTo: (n, digits = 2) => claim(Math.abs(actual - n) < 10 ** -digits / 2, `${show(actual)} to be close to ${show(n)} (${digits} digits)`),
    toContain: (e) => claim(typeof actual === 'string' ? actual.includes(e) : [...actual].includes(e), `${show(actual)} to contain ${show(e)}`),
    toContainEqual: (e) => claim([...actual].some((v) => equals(v, e)), `${show(actual)} to contain an item equal to ${show(e)}`),
    toHaveLength: (n) => claim(actual?.length === n, `${show(actual)} to have length ${n}, it has ${actual?.length}`),
    toHaveProperty: (path, ...value) => {
      const got = getPath(actual, path);
      if (value.length === 0) return claim(got.found, `${show(actual)} to have property ${show(path)}`);
      return claim(got.found && equals(got.value, value[0]), `${show(actual)} to have property ${show(path)} equal to ${show(value[0])}`);
    },
    toMatch: (re) => claim(typeof re === 'string' ? String(actual).includes(re) : re.test(String(actual)), `${show(actual)} to match ${show(re)}`),
    toHaveBeenCalled: () => claim(actual?._isMockFunction === true && actual.mock.calls.length > 0, `${show(actual)} to have been called`),
    toHaveBeenCalledOnce: () => claim(actual?._isMockFunction === true && actual.mock.calls.length === 1, `${show(actual)} to have been called once, it was called ${actual?.mock?.calls?.length ?? 0} times`),
    toHaveBeenCalledTimes: (n) => claim(actual?._isMockFunction === true && actual.mock.calls.length === n, `${show(actual)} to have been called ${show(n)} times, it was called ${actual?.mock?.calls?.length ?? 0} times`),
    toHaveBeenCalledWith: (...expected) => claim(actual?._isMockFunction === true && actual.mock.calls.some((call) => equals(call, expected)), `${show(actual)} to have been called with ${show(expected)}, calls were ${show(actual?.mock?.calls ?? [])}`),
    toHaveBeenLastCalledWith: (...expected) => {
      const calls = actual?.mock?.calls ?? [];
      const last = calls[calls.length - 1];
      return claim(calls.length > 0 && equals(last, expected), `${show(actual)} to have been last called with ${show(expected)}, last call was ${show(last)}`);
    },
    toHaveReturned: () => claim(actual?._isMockFunction === true && actual.mock.results.some((result) => result.type === 'return'), `${show(actual)} to have returned`),
    toHaveReturnedWith: (expected) => claim(actual?._isMockFunction === true && actual.mock.results.some((result) => result.type === 'return' && equals(result.value, expected)), `${show(actual)} to have returned with ${show(expected)}`),
    toMatchSnapshot: (propertyMatchers) => {
      const key = snapshotKey();
      const store = snapshotStore();
      const serialized = snapshotValue(actual);
      const existing = store.entries.get(key);
      if (existing === undefined) {
        store.entries.set(key, serialized);
        store.dirty = true;
        claim(propertyMatchers === undefined || matchesObject(actual, propertyMatchers), `${show(actual)} to match snapshot properties ${show(propertyMatchers)}`);
        return;
      }
      const properties = propertyMatchers === undefined || matchesObject(actual, propertyMatchers);
      claim(properties && existing === serialized, `${show(actual)} to match snapshot ${JSON.stringify(key)}\n  snapshot: ${existing}\n  received: ${serialized}`);
    },
    toMatchInlineSnapshot: (expected) => {
      const serialized = snapshotValue(actual);
      if (expected === undefined) {
        claim(false, `inline snapshot needs an expected value; received ${serialized}`);
        return;
      }
      claim(String(expected).trim() === serialized.trim(), `${serialized} to match inline snapshot ${show(expected)}`);
    },
    toThrowErrorMatchingSnapshot: () => {
      let thrown;
      let threw = false;
      try {
        if (typeof actual === 'function') actual();
        else throw actual;
      } catch (e) {
        threw = true;
        thrown = e;
      }
      const key = snapshotKey();
      const store = snapshotStore();
      const text = thrown instanceof Error ? thrown.message : String(thrown);
      const existing = store.entries.get(key);
      if (!threw) {
        claim(false, 'a throw, nothing was thrown');
        return;
      }
      if (existing === undefined) {
        store.entries.set(key, text);
        store.dirty = true;
        claim(true, `a throw matching snapshot ${JSON.stringify(key)}`);
        return;
      }
      claim(existing === text, `a thrown error matching snapshot ${JSON.stringify(key)}\n  snapshot: ${existing}\n  received: ${text}`);
    },
    toThrow: (expected) => {
      if (typeof actual !== 'function') throw new TypeError('toThrow expects a function');
      let thrown;
      let threw = false;
      try {
        actual();
      } catch (e) {
        threw = true;
        thrown = e;
      }
      return claim(threw && thrownMatches(thrown, expected), `a throw${expected === undefined ? '' : ` matching ${show(expected)}`}, ${threw ? `got ${show(thrown)}` : 'nothing was thrown'}`);
    },
  };
  for (const [name, definition] of state.customMatchers) {
    out[name] = (...args) => {
      const context = {
        isNot: negated,
        equals,
        utils: { stringify: show, printReceived: show, printExpected: show, matcherHint: (hint) => hint },
      };
      const finish = (result) => {
        if (!result || typeof result !== 'object' || typeof result.pass !== 'boolean') {
          throw new TypeError(`custom matcher "${name}" must return { pass, message }`);
        }
        state.assertions++;
        if (result.pass === negated) {
          const detail = typeof result.message === 'function' ? result.message() : typeof result.message === 'string' ? result.message : `${show(actual)} failed ${name}`;
          throw new AssertionFailed(`${negated ? 'expected not: ' : 'expected: '}${detail}`);
        }
      };
      const result = definition.call(context, actual, ...args);
      if (result && typeof result.then === 'function') return Promise.resolve(result).then(finish);
      return finish(result);
    };
  }
  return out;
}

function thrownMatches(thrown, expected) {
  if (expected === undefined) return true;
  const message = thrown instanceof Error ? thrown.message : String(thrown);
  if (typeof expected === 'string') return message.includes(expected);
  if (expected instanceof RegExp) return expected.test(message);
  if (typeof expected === 'function') return thrown instanceof expected;
  if (expected instanceof Error) return message === expected.message;
  return false;
}

/** `resolves`/`rejects`: the same matchers on a promise's value or reason, awaited. */
function settled(promise, negated, wanted) {
  const sync = matchers(undefined, negated);
  const out = {};
  for (const name of Object.keys(sync)) {
    out[name] = async (...args) => {
      let value;
      let ok;
      try {
        value = await promise;
        ok = true;
      } catch (e) {
        value = e;
        ok = false;
      }
      if (ok !== (wanted === 'resolves')) {
        state.assertions++;
        throw new AssertionFailed(`expected the promise to ${wanted === 'resolves' ? 'resolve' : 'reject'}, it ${ok ? 'resolved' : 'rejected'} with ${show(value)}`);
      }
      // `rejects.toThrow(x)` reads the reason as what was thrown.
      const subject = name === 'toThrow' ? () => { throw value; } : value;
      return matchers(subject, negated)[name](...args);
    };
  }
  return out;
}

export function expect(actual) {
  const m = matchers(actual, false);
  m.not = matchers(actual, true);
  m.resolves = settled(actual, false, 'resolves');
  m.rejects = settled(actual, false, 'rejects');
  m.resolves.not = settled(actual, true, 'resolves');
  m.rejects.not = settled(actual, true, 'rejects');
  return m;
}

/** Add custom matchers: each receives `(received, ...args)` with `this.isNot`, `this.equals`, `this.utils`. */
expect.extend = (definitions) => {
  for (const [name, definition] of Object.entries(definitions)) {
    if (typeof definition !== 'function') throw new TypeError(`expect.extend: ${name} is not a function`);
    state.customMatchers.set(name, definition);
  }
};

/** Retry a matcher over `fn`'s value until it passes or the timeout expires. */
expect.poll = (fn, options = {}) => {
  const settings = typeof options === 'number' ? { timeout: options } : options;
  const names = Object.keys(matchers(undefined, false));
  const make = (negated) => {
    const out = {};
    for (const name of names) {
      out[name] = async (...args) => {
        const timeout = settings.timeout ?? 1000;
        const interval = settings.interval ?? 50;
        const deadline = realNow() + timeout;
        let last = null;
        for (;;) {
          try {
            const value = await fn();
            await matchers(value, negated)[name](...args);
            return;
          } catch (e) {
            last = e;
          }
          if (realNow() >= deadline) throw last ?? new AssertionFailed(`poll timed out after ${timeout}ms`);
          await sleepReal(interval);
        }
      };
    }
    return out;
  };
  const poll = make(false);
  poll.not = make(true);
  return poll;
};
