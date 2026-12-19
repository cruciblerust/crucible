import { expect, it, vi } from 'vitest';
import { bump } from '../src/counter.mjs';

vi.mock('../src/counter.mjs');

it('auto-mocks a module without a factory', () => {
  expect(bump()).toBeUndefined();
  expect(bump).toHaveBeenCalledTimes(1);
});
