import { expect, it } from 'vitest';

const double = (n: number): number => n * 2;

it('runs TypeScript with its types stripped', () => {
  expect(double(21)).toBe(42);
});
