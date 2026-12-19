// The `vi` helpers the built-in Vitest-style API exposes: mocks and spies
// (`vi.fn`, `vi.spyOn`, clear/reset/restore), fake timers (`vi.useFakeTimers`,
// advance/run, `vi.setSystemTime`) and module mocking (`vi.mock`, `vi.hoisted`,
// `vi.doMock`, `vi.unmock`, `vi.importActual`, `vi.importMock`).
import { importActual, importMock, registerMock, resetMocks, resetModules, unmock } from './mocks.mjs';

const RUNTIME = Symbol.for('crucible.js.vi');
const runtime = (globalThis[RUNTIME] ??= {
  mocks: new Set(),
  globals: new Map(),
  timers: {
    active: false,
    now: 0,
    nextId: 1,
    scheduled: new Map(),
    real: null,
  },
});

function isMockFunction(fn) {
  return typeof fn === 'function' && fn._isMockFunction === true;
}

function clearMock(mock) {
  mock.mock.calls.length = 0;
  mock.mock.instances.length = 0;
  mock.mock.contexts.length = 0;
  mock.mock.results.length = 0;
  mock.mock.lastCall = undefined;
}

function resetMock(mock) {
  clearMock(mock);
  mock._impl = undefined;
  mock._once.length = 0;
}

function createMock(impl) {
  const mock = function (...args) {
    mock.mock.calls.push(args);
    mock.mock.instances.push(this);
    mock.mock.contexts.push(this);
    mock.mock.lastCall = args;
    const next = mock._once.length > 0 ? mock._once.shift() : { kind: 'call', fn: mock._impl };
    const result = { type: 'return', value: undefined };
    try {
      if (next.kind === 'throw') {
        result.type = 'throw';
        result.value = next.value;
        throw next.value;
      }
      if (next.kind === 'resolve') {
        result.value = Promise.resolve(next.value);
      } else if (next.kind === 'reject') {
        result.value = Promise.reject(next.value);
      } else if (typeof next.fn === 'function') {
        result.value = next.fn.apply(this, args);
      }
    } catch (e) {
      if (result.type !== 'throw') {
        result.type = 'throw';
        result.value = e;
      }
      mock.mock.results.push(result);
      throw e;
    }
    mock.mock.results.push(result);
    return result.value;
  };
  mock._isMockFunction = true;
  mock._impl = typeof impl === 'function' ? impl : undefined;
  mock._once = [];
  mock.mock = { calls: [], instances: [], contexts: [], results: [], lastCall: undefined };
  mock.getMockImplementation = () => mock._impl;
  mock.mockImplementation = (fn) => {
    mock._impl = fn;
    return mock;
  };
  mock.mockImplementationOnce = (fn) => {
    mock._once.push({ kind: 'call', fn });
    return mock;
  };
  mock.mockReturnValue = (value) => {
    mock._impl = () => value;
    return mock;
  };
  mock.mockReturnValueOnce = (value) => {
    mock._once.push({ kind: 'call', fn: () => value });
    return mock;
  };
  mock.mockResolvedValue = (value) => {
    mock._impl = () => Promise.resolve(value);
    return mock;
  };
  mock.mockResolvedValueOnce = (value) => {
    mock._once.push({ kind: 'resolve', value });
    return mock;
  };
  mock.mockRejectedValue = (value) => {
    mock._impl = () => Promise.reject(value);
    return mock;
  };
  mock.mockRejectedValueOnce = (value) => {
    mock._once.push({ kind: 'reject', value });
    return mock;
  };
  mock.mockClear = () => {
    clearMock(mock);
    return mock;
  };
  mock.mockReset = () => {
    resetMock(mock);
    return mock;
  };
  mock.mockRestore = () => {
    resetMock(mock);
    return mock;
  };
  mock.mockName = () => mock;
  runtime.mocks.add(mock);
  return mock;
}

function fakeSetTimeout(fn, delay = 0, ...args) {
  const timers = runtime.timers;
  const id = timers.nextId++;
  const ms = Math.max(0, Number(delay) || 0);
  timers.scheduled.set(id, { id, fn, args, time: timers.now + ms, interval: null });
  return id;
}

function fakeClearTimeout(id) {
  runtime.timers.scheduled.delete(id);
}

function fakeSetInterval(fn, delay = 0, ...args) {
  const timers = runtime.timers;
  const id = timers.nextId++;
  const ms = Math.max(1, Number(delay) || 0);
  timers.scheduled.set(id, { id, fn, args, time: timers.now + ms, interval: ms });
  return id;
}

function fakeClearInterval(id) {
  runtime.timers.scheduled.delete(id);
}

function fakeDate(realDate, timers) {
  function Date(...args) {
    if (!new.target) return new realDate(timers.now).toString();
    if (args.length === 0) return new realDate(timers.now);
    return new realDate(...args);
  }
  Date.prototype = realDate.prototype;
  Date.now = () => timers.now;
  Date.parse = realDate.parse;
  Date.UTC = realDate.UTC;
  return Date;
}

function nextTimer(target) {
  const timers = runtime.timers;
  let next = null;
  for (const timer of timers.scheduled.values()) {
    if (timer.time > target) continue;
    if (next === null || timer.time < next.time || (timer.time === next.time && timer.id < next.id)) next = timer;
  }
  return next;
}

function takeTimer(timer) {
  const timers = runtime.timers;
  timers.now = timer.time;
  if (timer.interval === null) {
    timers.scheduled.delete(timer.id);
  } else {
    timer.time = timers.now + timer.interval;
  }
}

function fire(timer, asyncMode) {
  const timers = runtime.timers;
  takeTimer(timer);
  const value = timer.fn(...timer.args);
  if (asyncMode && value && typeof value.then === 'function') return value.then(() => undefined);
  return undefined;
}

async function flushAsync(value) {
  if (value && typeof value.then === 'function') await value;
  // Let promise callbacks queued by a timer settle before the next timer.
  await Promise.resolve();
  await Promise.resolve();
}

function advanceBy(ms, asyncMode) {
  const target = runtime.timers.now + Math.max(0, Number(ms) || 0);
  let steps = 0;
  const step = () => {
    if (++steps > 100_000) throw new Error('advanceTimersByTime ran 100000 timers; is an interval never cleared?');
    const timer = nextTimer(target);
    if (timer === null) {
      runtime.timers.now = target;
      return null;
    }
    const fired = fire(timer, asyncMode);
    if (!asyncMode) return step();
    if (fired && typeof fired.then === 'function') return fired.then(() => step());
    return step();
  };
  if (!asyncMode) {
    step();
    return undefined;
  }
  return (async () => {
    let pending = step();
    while (pending && typeof pending.then === 'function') {
      await pending;
      pending = step();
    }
  })();
}

function runAll(asyncMode) {
  let steps = 0;
  const step = () => {
    if (++steps > 100_000) throw new Error('runAllTimers ran 100000 timers; is an interval never cleared?');
    let next = null;
    for (const timer of runtime.timers.scheduled.values()) {
      if (next === null || timer.time < next.time || (timer.time === next.time && timer.id < next.id)) next = timer;
    }
    if (next === null) return null;
    const fired = fire(next, asyncMode);
    if (!asyncMode) return step();
    if (fired && typeof fired.then === 'function') return fired.then(() => step());
    return step();
  };
  if (!asyncMode) {
    step();
    return undefined;
  }
  return (async () => {
    let pending = step();
    while (pending && typeof pending.then === 'function') {
      await pending;
      pending = step();
    }
  })();
}

function runOnlyPending() {
  const timers = runtime.timers;
  const pending = [...timers.scheduled.values()].sort((a, b) => a.time - b.time || a.id - b.id);
  for (const timer of pending) {
    if (!timers.scheduled.has(timer.id)) continue;
    timers.now = timer.time;
    if (timer.interval === null) timers.scheduled.delete(timer.id);
    else timer.time = timers.now + timer.interval;
    timer.fn(...timer.args);
  }
}

export const vi = {
  fn(impl) {
    return createMock(impl);
  },

  spyOn(object, key) {
    const original = object[key];
    if (typeof original !== 'function') {
      throw new TypeError(`vi.spyOn: ${String(key)} is not a function`);
    }
    const spy = createMock(function (...args) {
      return original.apply(this, args);
    });
    spy.mockRestore = () => {
      resetMock(spy);
      object[key] = original;
      runtime.mocks.delete(spy);
      return spy;
    };
    try {
      object[key] = spy;
    } catch {
      Object.defineProperty(object, key, { configurable: true, writable: true, value: spy });
    }
    return spy;
  },

  isMockFunction,
  clearAllMocks() {
    for (const mock of runtime.mocks) clearMock(mock);
  },
  resetAllMocks() {
    for (const mock of runtime.mocks) resetMock(mock);
  },
  restoreAllMocks() {
    for (const mock of [...runtime.mocks]) {
      if (mock.mockRestore) mock.mockRestore();
      else resetMock(mock);
    }
  },

  stubGlobal(name, value) {
    if (!runtime.globals.has(name)) runtime.globals.set(name, Object.getOwnPropertyDescriptor(globalThis, name));
    Object.defineProperty(globalThis, name, { configurable: true, writable: true, value });
  },
  unstubAllGlobals() {
    for (const [name, descriptor] of runtime.globals) {
      if (descriptor) Object.defineProperty(globalThis, name, descriptor);
      else delete globalThis[name];
    }
    runtime.globals.clear();
  },

  useFakeTimers() {
    const timers = runtime.timers;
    if (timers.active) return vi;
    timers.real ??= {
      setTimeout: globalThis.setTimeout,
      clearTimeout: globalThis.clearTimeout,
      setInterval: globalThis.setInterval,
      clearInterval: globalThis.clearInterval,
      Date: globalThis.Date,
    };
    timers.now = timers.real.Date.now();
    timers.scheduled.clear();
    timers.active = true;
    globalThis.setTimeout = fakeSetTimeout;
    globalThis.clearTimeout = fakeClearTimeout;
    globalThis.setInterval = fakeSetInterval;
    globalThis.clearInterval = fakeClearInterval;
    globalThis.Date = fakeDate(timers.real.Date, timers);
    return vi;
  },

  useRealTimers() {
    const timers = runtime.timers;
    if (!timers.active || timers.real === null) return vi;
    globalThis.setTimeout = timers.real.setTimeout;
    globalThis.clearTimeout = timers.real.clearTimeout;
    globalThis.setInterval = timers.real.setInterval;
    globalThis.clearInterval = timers.real.clearInterval;
    globalThis.Date = timers.real.Date;
    timers.scheduled.clear();
    timers.active = false;
    return vi;
  },

  setSystemTime(date) {
    runtime.timers.now = date instanceof Date ? date.getTime() : typeof date === 'number' ? date : Date.parse(date);
    return vi;
  },
  getRealSystemTime() {
    const realDate = runtime.timers.real?.Date ?? globalThis.Date;
    return realDate.now();
  },
  getTimerCount() {
    return runtime.timers.scheduled.size;
  },
  clearAllTimers() {
    runtime.timers.scheduled.clear();
    return vi;
  },
  advanceTimersByTime(ms) {
    return advanceBy(ms, false) ?? vi;
  },
  advanceTimersByTimeAsync(ms) {
    return advanceBy(ms, true).then(() => vi);
  },
  advanceTimersToNextTimer() {
    const timers = runtime.timers;
    let next = null;
    for (const timer of timers.scheduled.values()) {
      if (next === null || timer.time < next.time || (timer.time === next.time && timer.id < next.id)) next = timer;
    }
    if (next !== null) {
      timers.now = next.time;
      fire(next, false);
    }
    return vi;
  },
  async advanceTimersToNextTimerAsync() {
    const timers = runtime.timers;
    let next = null;
    for (const timer of timers.scheduled.values()) {
      if (next === null || timer.time < next.time || (timer.time === next.time && timer.id < next.id)) next = timer;
    }
    if (next !== null) {
      timers.now = next.time;
      await flushAsync(fire(next, true));
    }
    return vi;
  },
  runAllTimers() {
    return runAll(false) ?? vi;
  },
  runAllTimersAsync() {
    return runAll(true).then(() => vi);
  },
  runOnlyPendingTimers() {
    runOnlyPending();
    return vi;
  },
  async runOnlyPendingTimersAsync() {
    const timers = runtime.timers;
    const pending = [...timers.scheduled.values()].sort((a, b) => a.time - b.time || a.id - b.id);
    for (const timer of pending) {
      if (!timers.scheduled.has(timer.id)) continue;
      timers.now = timer.time;
      if (timer.interval === null) timers.scheduled.delete(timer.id);
      else timer.time = timers.now + timer.interval;
      await flushAsync(timer.fn(...timer.args));
    }
    return vi;
  },

  mock(specifier, factory) {
    registerMock(specifier, factory);
  },
  hoisted(factory) {
    return factory();
  },
  doMock(specifier, factory) {
    registerMock(specifier, factory);
  },
  unmock(specifier) {
    unmock(specifier);
  },
  resetModules() {
    resetModules();
  },
  importActual(specifier) {
    return importActual(specifier);
  },
  importMock(specifier) {
    return importMock(specifier);
  },

  /** Internal: a fresh file starts with real timers and no mocks or stubs. */
  _reset() {
    vi.useRealTimers();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
    runtime.mocks.clear();
    resetMocks();
  },
};

/** Real wall clock and sleep, unaffected by fake timers (expect.poll). */
export function realNow() {
  const timers = runtime.timers;
  const realDate = timers.active && timers.real ? timers.real.Date : globalThis.Date;
  return realDate.now();
}

export function sleepReal(ms) {
  const timers = runtime.timers;
  const schedule = timers.active && timers.real ? timers.real.setTimeout : globalThis.setTimeout;
  return new Promise((resolve) => schedule(resolve, ms));
}
