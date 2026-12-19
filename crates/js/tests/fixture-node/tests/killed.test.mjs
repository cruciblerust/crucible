import { it } from 'vitest';

it('kills its own process', () => {
  process.kill(process.pid, 'SIGKILL');
});
