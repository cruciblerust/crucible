import { it } from 'vitest';
import { nothing } from './no-such-module.mjs';
it('never runs', () => nothing());
