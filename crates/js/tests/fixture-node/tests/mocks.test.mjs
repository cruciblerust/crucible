import { expect, it, vi } from 'vitest';
import * as math from '../src/math.mjs';
import multiply, { add, origin } from '../src/math.mjs';
import { describeSum } from '../src/app.mjs';
import { add as reAdd, origin as reOrigin } from '../src/reexport.mjs';

const hoisted = vi.hoisted(() => ({ add: vi.fn((a, b) => a + b + 10) }));
vi.mock('../src/math.mjs', () => ({
  add: hoisted.add,
  origin: 'mock',
  default: (a, b) => a * b + 1,
}));

it('mocks direct, transitive, namespace and default imports', () => {
  expect(origin).toBe('mock');
  expect(add(1, 2)).toBe(13);
  expect(math.origin).toBe('mock');
  expect(math.add(1, 2)).toBe(13);
  expect(multiply(2, 3)).toBe(7);
  expect(describeSum(2, 3)).toBe('mock:15:7');
  expect(reOrigin).toBe('mock');
  expect(reAdd(1, 2)).toBe(13);
  expect(hoisted.add).toHaveBeenCalledWith(1, 2);
});

it('importActual loads the real module; doMock and dynamic import use the registry', async () => {
  const real = await vi.importActual('../src/math.mjs');
  expect(real.add(2, 3)).toBe(5);
  expect(real.origin).toBe('real');
  vi.doMock('../src/math.mjs', () => ({ add: () => 99, origin: 'do', default: () => 0 }));
  const dynamic = await import('../src/math.mjs');
  expect(dynamic.add(1, 1)).toBe(99);
  expect(dynamic.origin).toBe('do');
  vi.unmock('../src/math.mjs');
  vi.resetModules();
  const unmocked = await import('../src/math.mjs');
  expect(unmocked.add(2, 3)).toBe(5);
});
