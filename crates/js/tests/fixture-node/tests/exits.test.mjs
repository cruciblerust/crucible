import { expect, it } from 'vitest';

it('calls process.exit', () => {
  process.exit(3);
});

it('runs after it', () => {
  expect(true).toBe(true);
});
