import { afterEach, describe, expect, it, vi } from 'vitest';

afterEach(() => {
  vi.useRealTimers();
});

describe('vi mocks and spies', () => {
  it('fn records calls, results and one-shot implementations', () => {
    const double = vi.fn((n) => n * 2);
    double.mockReturnValueOnce(7);
    expect(double(3)).toBe(7);
    expect(double(4)).toBe(8);
    expect(double).toHaveBeenCalledTimes(2);
    expect(double).toHaveBeenCalledWith(3);
    expect(double).toHaveBeenLastCalledWith(4);
    expect(double).toHaveReturnedWith(8);
    double.mockResolvedValueOnce(9);
    return expect(double(1)).resolves.toBe(9);
  });

  it('spyOn wraps a method and restores it', () => {
    const cart = {
      total(n) {
        return n * 3;
      },
    };
    const spy = vi.spyOn(cart, 'total').mockReturnValue(42);
    expect(cart.total(5)).toBe(42);
    expect(spy).toHaveBeenCalledWith(5);
    spy.mockRestore();
    expect(cart.total(5)).toBe(15);
  });

  it('clearAllMocks, resetAllMocks and restoreAllMocks work', () => {
    const one = vi.fn(() => 1);
    one();
    vi.clearAllMocks();
    expect(one).not.toHaveBeenCalled();
    expect(one()).toBe(1);
    vi.resetAllMocks();
    expect(one()).toBeUndefined();
  });
});

describe('fake timers', () => {
  it('advances time, intervals and Date', () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date('2020-01-01T00:00:00Z'));
    expect(Date.now()).toBe(1577836800000);
    const ticks = [];
    const id = setInterval(() => ticks.push(Date.now()), 10);
    setTimeout(() => ticks.push('timeout'), 25);
    vi.advanceTimersByTime(24);
    expect(ticks).toEqual([1577836800010, 1577836800020]);
    vi.advanceTimersByTime(1);
    expect(ticks).toEqual([1577836800010, 1577836800020, 'timeout']);
    clearInterval(id);
    vi.advanceTimersByTime(100);
    expect(ticks).toHaveLength(3);
    vi.useRealTimers();
  });

  it('advances async timers and awaits their promises', async () => {
    vi.useFakeTimers();
    let done = false;
    setTimeout(async () => {
      await Promise.resolve();
      done = true;
    }, 50);
    await vi.advanceTimersByTimeAsync(50);
    expect(done).toBe(true);
    vi.useRealTimers();
  });
});

describe('custom matchers, poll and snapshots', () => {
  it('extend adds a matcher and poll retries', async () => {
    expect.extend({
      toBeDivisibleBy(received, divisor) {
        return { pass: received % divisor === 0, message: () => `${received} is not divisible by ${divisor}` };
      },
    });
    expect(12).toBeDivisibleBy(3);
    expect(12).not.toBeDivisibleBy(5);
    let n = 0;
    await expect.poll(() => ++n, { interval: 5, timeout: 500 }).toBe(3);
    expect({ a: 1 }).toMatchInlineSnapshot(`
      {
        "a": 1,
      }
    `);
  });
});
