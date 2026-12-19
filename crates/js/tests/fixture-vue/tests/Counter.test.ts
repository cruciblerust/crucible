import { createSSRApp, h } from 'vue';
import { renderToString } from 'vue/server-renderer';
import { describe, expect, it } from 'vitest';
import Counter from '@/Counter.vue';

describe('Counter.vue', () => {
  it('renders its props through the project plugin and alias', async () => {
    const html = await renderToString(createSSRApp({ render: () => h(Counter, { start: 3, label: 'Clicks' }) }));
    expect(html).toContain('Clicks: 3 (6)');
    expect(html).toMatch(/<button class="counter">/);
  });

  it('fails where the markup differs', async () => {
    const html = await renderToString(createSSRApp({ render: () => h(Counter, { start: 1, label: 'x' }) }));
    expect(html).toContain('x: 1 (3)');
  });
});
