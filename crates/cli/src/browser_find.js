// The native browser's selector engine, as Playwright reads a selector: `a >> b` narrows
// step by step, `role=button[name="Save"]` reads ARIA roles and names, `text=` the text an
// element shows, `css=` and `xpath=` (or a leading `//`) their own language, anything else
// is CSS. `find(selector)` returns the matching elements in document order.
const find = (selector) => {
  const parts = [];
  let depth = 0;
  let quote = '';
  let current = '';
  for (let i = 0; i < selector.length; i++) {
    const c = selector[i];
    if (quote) {
      current += c;
      if (c === '\\') current += selector[++i] ?? '';
      else if (c === quote) quote = '';
      continue;
    }
    if (depth > 0 && (c === '"' || c === "'")) quote = c;
    if (c === '[' || c === '(') depth++;
    if (c === ']' || c === ')') depth--;
    if (depth === 0 && c === '>' && selector[i + 1] === '>') {
      parts.push(current);
      current = '';
      i++;
      continue;
    }
    current += c;
  }
  parts.push(current);

  const squash = (text) => (text ?? '').replace(/\s+/g, ' ').trim();
  const hidden = (el) => !el.checkVisibility({ checkVisibilityCSS: true }) || !!el.closest('[aria-hidden="true"]');

  const INPUTS = { button: 'button', submit: 'button', reset: 'button', image: 'button', checkbox: 'checkbox', radio: 'radio', range: 'slider', number: 'spinbutton', search: 'searchbox', email: 'textbox', tel: 'textbox', url: 'textbox', text: 'textbox' };
  const TAGS = { button: 'button', textarea: 'textbox', li: 'listitem', ul: 'list', ol: 'list', menu: 'list', nav: 'navigation', main: 'main', aside: 'complementary', article: 'article', table: 'table', tr: 'row', td: 'cell', th: 'columnheader', thead: 'rowgroup', tbody: 'rowgroup', tfoot: 'rowgroup', form: 'form', dialog: 'dialog', option: 'option', progress: 'progressbar', hr: 'separator', fieldset: 'group', details: 'group', output: 'status', p: 'paragraph' };
  const roleOf = (el) => {
    const explicit = el.getAttribute('role');
    if (explicit?.trim()) return explicit.trim().split(/\s+/)[0].toLowerCase();
    const tag = el.tagName.toLowerCase();
    if (tag === 'input') return INPUTS[(el.getAttribute('type') || 'text').toLowerCase()] ?? null;
    if (tag === 'a' || tag === 'area') return el.hasAttribute('href') ? 'link' : null;
    if (/^h[1-6]$/.test(tag)) return 'heading';
    if (tag === 'select') return el.multiple || el.size > 1 ? 'listbox' : 'combobox';
    if (tag === 'img') return el.getAttribute('alt') === '' ? 'presentation' : 'img';
    if (tag === 'section') return el.hasAttribute('aria-label') || el.hasAttribute('aria-labelledby') ? 'region' : null;
    if (tag === 'header' || tag === 'footer') return el.closest('article,aside,main,nav,section') ? null : tag === 'header' ? 'banner' : 'contentinfo';
    return TAGS[tag] ?? null;
  };
  const FROM_CONTENT = new Set(['button', 'link', 'heading', 'cell', 'columnheader', 'listitem', 'option', 'tab', 'menuitem', 'checkbox', 'radio', 'row', 'status', 'dialog']);
  const nameOf = (el, role) => {
    const by = el.getAttribute('aria-labelledby');
    if (by) {
      const named = squash(by.split(/\s+/).map((id) => document.getElementById(id)?.textContent ?? '').join(' '));
      if (named) return named;
    }
    const label = squash(el.getAttribute('aria-label'));
    if (label) return label;
    if (el.labels?.length) return squash([...el.labels].map((l) => l.textContent).join(' '));
    const tag = el.tagName.toLowerCase();
    if (tag === 'img' || (tag === 'input' && el.type === 'image')) return squash(el.getAttribute('alt'));
    if (tag === 'input' && ['button', 'submit', 'reset'].includes(el.type)) return squash(el.value) || (el.type === 'submit' ? 'Submit' : el.type === 'reset' ? 'Reset' : '');
    if (FROM_CONTENT.has(role)) {
      const content = squash(el.textContent);
      if (content) return content;
    }
    return squash(el.getAttribute('title'));
  };
  const state = (el, key) => {
    const aria = (name) => el.getAttribute(name);
    switch (key) {
      case 'checked': return el.checked ?? (aria('aria-checked') === 'true');
      case 'disabled': return el.disabled === true || aria('aria-disabled') === 'true' || !!el.closest('fieldset[disabled]');
      case 'selected': return el.selected ?? (aria('aria-selected') === 'true');
      case 'expanded': return el.tagName === 'DETAILS' ? el.open : aria('aria-expanded') === 'true';
      case 'pressed': return aria('aria-pressed') === 'true';
      case 'level': return /^H[1-6]$/.test(el.tagName) ? Number(el.tagName[1]) : Number(aria('aria-level') ?? 0);
      default: return undefined;
    }
  };

  const text = (part, root) => {
    const quoted = /^(["'])(.*)\1(s|i)?$/s.exec(part);
    const wanted = squash(quoted ? quoted[2] : part);
    const lower = wanted.toLowerCase();
    const holds = (el) => {
      const shown = squash(el.textContent);
      return quoted && quoted[3] !== 'i' ? shown === wanted : shown.toLowerCase().includes(lower);
    };
    const all = [...(root === document ? document.body : root).querySelectorAll('*')];
    return all.filter((el) => holds(el) && ![...el.children].some(holds));
  };

  const role = (part, root) => {
    const head = /^([\w-]+)/.exec(part);
    if (!head) return [];
    const options = {};
    const option = /\[\s*([\w-]+)\s*(?:=\s*("(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'|[^\]\s]*)\s*([si])?)?\s*\]/g;
    for (const m of part.slice(head[0].length).matchAll(option)) {
      const raw = m[2] ?? 'true';
      const unquoted = /^["']/.test(raw) ? raw.slice(1, -1).replace(/\\(.)/g, '$1') : raw;
      options[m[1].toLowerCase()] = { value: unquoted, flag: m[3] };
    }
    const wanted = head[1].toLowerCase();
    return [...root.querySelectorAll('*')].filter((el) => {
      if (roleOf(el) !== wanted) return false;
      if (!('include-hidden' in options && options['include-hidden'].value !== 'false') && hidden(el)) return false;
      for (const [key, { value, flag }] of Object.entries(options)) {
        if (key === 'include-hidden') continue;
        if (key === 'name') {
          const name = nameOf(el, wanted);
          if (flag === 's' ? name !== squash(value) : !name.toLowerCase().includes(squash(value).toLowerCase())) return false;
        } else if (key === 'level') {
          if (state(el, 'level') !== Number(value)) return false;
        } else if (['checked', 'disabled', 'selected', 'expanded', 'pressed'].includes(key)) {
          if (state(el, key) !== (value !== 'false')) return false;
        }
      }
      return true;
    });
  };

  const one = (part, root) => {
    if (part.startsWith('text=')) return text(part.slice(5).trim(), root);
    if (part.startsWith('role=')) return role(part.slice(5).trim(), root);
    if (part.startsWith('css=')) return [...root.querySelectorAll(part.slice(4))];
    if (part.startsWith('xpath=') || part.startsWith('//') || part.startsWith('..')) {
      const path = part.startsWith('xpath=') ? part.slice(6) : part;
      const found = document.evaluate(path, root, null, XPathResult.ORDERED_NODE_SNAPSHOT_TYPE, null);
      return Array.from({ length: found.snapshotLength }, (_, i) => found.snapshotItem(i)).filter((n) => n.nodeType === 1);
    }
    return [...root.querySelectorAll(part)];
  };

  let roots = [document];
  for (const part of parts) {
    const next = new Set();
    for (const root of roots) for (const el of one(part.trim(), root)) next.add(el);
    roots = [...next];
  }
  return roots;
};
