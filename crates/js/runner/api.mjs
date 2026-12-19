// The test API a test file imports as `vitest`: describe, it/test, the
// hooks and expect. The runner answers the `vitest` import with this file,
// so a suite written for Vitest runs with no Vitest installed.
//
// The tree lives on globalThis, under a registered symbol: the runner imports
// this file through Node, and a test file loaded through Vite gets a module
// instance of its own; both reach the one tree.
import { inspect } from 'node:util';
import { equals } from './equals.mjs';

const KEY = Symbol.for('crucible.js.state');
/** @type {{ root: Suite, current: Suite, assertions: number, only: boolean }} */
const state = (globalThis[KEY] ??= (() => {
  const root = newSuite('', null, 'run');
  return { root, current: root, assertions: 0, only: false };
})());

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

/** A fresh tree, before the next file of a worker loads. */
export function _reset() {
  state.root = newSuite('', null, 'run');
  state.current = state.root;
  state.assertions = 0;
  state.only = false;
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
  return {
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
