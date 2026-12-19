import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, test } from 'vitest';

const order = [];

describe('outcomes', () => {
  it('passes', () => {
    expect(1 + 1).toBe(2);
  });
  it('fails', () => {
    expect({ a: 1 }).toEqual({ a: 2 });
  });
  it('errors', () => {
    throw new TypeError('not an expectation');
  });
  it.skip('is skipped', () => {
    expect(true).toBe(false);
  });
  it.todo('is to do');
  it('asserts nothing', () => {});
  it('awaits', async () => {
    await expect(Promise.resolve(3)).resolves.toBe(3);
    await expect(Promise.reject(new Error('no'))).rejects.toThrow('no');
  });
  it('times out', () => new Promise(() => {}), 50);
  it('leaves a rejection behind', () => {
    expect(true).toBe(true);
    Promise.reject(new Error('left behind'));
  });
  it('prints', () => {
    console.log('hello from a test');
    expect('ab').toContain('b');
  });
});

describe('hooks', () => {
  beforeAll(() => order.push('beforeAll'));
  beforeEach(() => order.push('beforeEach'));
  afterEach(() => order.push('afterEach'));
  afterAll(() => order.push('afterAll'));
  describe('inner', () => {
    beforeEach(() => order.push('inner beforeEach'));
    test('one', () => {
      order.push('one');
      expect(order).toEqual(['beforeAll', 'beforeEach', 'inner beforeEach', 'one']);
    });
  });
});

describe('each', () => {
  it.each([[1, 1, 2], [2, 3, 5]])('%i + %i = %i', (a, b, sum) => {
    expect(a + b).toBe(sum);
  });
});
