import multiply, { add, origin } from './math.mjs';

export function describeSum(a, b) {
  return `${origin}:${add(a, b)}:${multiply(a, b)}`;
}
