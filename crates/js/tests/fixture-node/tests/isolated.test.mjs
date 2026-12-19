import { expect, it } from 'vitest';
import { bump } from '../src/counter.mjs';

it('sees its own module graph, fresh', () => {
  expect(bump()).toBe(1);
});
