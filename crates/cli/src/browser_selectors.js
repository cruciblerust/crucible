const __crucibleSelect = (() => {
  const ignored = new Set(['SCRIPT', 'STYLE', 'NOSCRIPT', 'TEMPLATE']);
  const validRoles = new Set([
    'alert', 'alertdialog', 'application', 'article', 'banner', 'blockquote', 'button', 'caption',
    'cell', 'checkbox', 'code', 'columnheader', 'combobox', 'complementary', 'contentinfo',
    'definition', 'deletion', 'dialog', 'directory', 'document', 'emphasis', 'feed', 'figure',
    'form', 'generic', 'grid', 'gridcell', 'group', 'heading', 'img', 'insertion', 'link', 'list',
    'listbox', 'listitem', 'log', 'main', 'mark', 'marquee', 'math', 'menu', 'menubar',
    'menuitem', 'menuitemcheckbox', 'menuitemradio', 'navigation', 'none', 'note', 'option',
    'paragraph', 'presentation', 'progressbar', 'radio', 'radiogroup', 'region', 'row', 'rowgroup',
    'rowheader', 'scrollbar', 'search', 'searchbox', 'separator', 'slider', 'spinbutton', 'status',
    'strong', 'subscript', 'superscript', 'switch', 'tab', 'table', 'tablist', 'tabpanel', 'term',
    'textbox', 'time', 'timer', 'toolbar', 'tooltip', 'tree', 'treegrid', 'treeitem',
  ]);

  const normalize = (value) => String(value ?? '')
    .replace(/[\u200b\u00ad]/g, '')
    .replace(/\s+/g, ' ')
    .trim();
  const fold = (value) => normalize(value).toLowerCase();

  function descendants(scope) {
    const found = [];
    const visit = (node) => {
      for (const child of node.children || []) {
        found.push(child);
        if (child.shadowRoot) visit(child.shadowRoot);
        visit(child);
      }
    };
    if (scope.nodeType === 1 && scope.shadowRoot) visit(scope.shadowRoot);
    visit(scope);
    return found;
  }

  function withSelf(scope) {
    return scope.nodeType === 1 ? [scope, ...descendants(scope)] : descendants(scope);
  }

  function queryCss(scope, selector) {
    const found = [];
    const visit = (root) => {
      for (const element of root.querySelectorAll(selector)) found.push(element);
      const scan = (node) => {
        for (const child of node.children || []) {
          if (child.shadowRoot) visit(child.shadowRoot);
          scan(child);
        }
      };
      scan(root);
    };
    if (scope.nodeType === 1 && scope.shadowRoot) visit(scope.shadowRoot);
    visit(scope);
    return [...new Set(found)];
  }

  function labelText(element) {
    const parts = [];
    if (element.labels) {
      for (const label of element.labels) parts.push(textFromContents(label));
    }
    const ariaLabel = element.getAttribute('aria-label');
    if (ariaLabel) parts.push(ariaLabel);
    const labelledBy = element.getAttribute('aria-labelledby');
    if (labelledBy) {
      const root = element.getRootNode ? element.getRootNode() : document;
      const lookup = (id) => root.getElementById ? root.getElementById(id) : document.getElementById(id);
      for (const id of labelledBy.trim().split(/\s+/)) {
        if (!id) continue;
        const reference = lookup(id);
        if (reference) parts.push(textFromContents(reference));
      }
    }
    return normalize(parts.join(' '));
  }

  function axInfo(element) {
    const store = globalThis.__crucibleAX;
    if (!store || typeof store.get !== 'function') return undefined;
    return store.get(element);
  }

  function parsePart(raw) {
    const equal = raw.indexOf('=');
    if (equal !== -1 && /^[a-zA-Z_0-9-+:*]+$/.test(raw.slice(0, equal).trim())) {
      return { name: raw.slice(0, equal).trim().toLowerCase(), body: raw.slice(equal + 1) };
    }
    if (raw.length > 1 && ((raw[0] === '"' && raw.at(-1) === '"') || (raw[0] === "'" && raw.at(-1) === "'"))) {
      return { name: 'text', body: raw };
    }
    if (/^\(*\/\//.test(raw) || raw.startsWith('..')) {
      return { name: 'xpath', body: raw };
    }
    return { name: 'css', body: raw };
  }

  function splitSelector(selector) {
    const parts = [];
    let start = 0;
    let index = 0;
    let quote = null;
    const append = () => {
      const raw = selector.slice(start, index).trim();
      if (!raw) throw new Error(`invalid selector: ${selector}`);
      parts.push(parsePart(raw));
    };
    const ignoreTextQuote = () => {
      const prefix = selector.slice(start, index);
      const match = /^\s*text\s*=(.*)$/.exec(prefix);
      return !!(match && match[1]);
    };
    while (index < selector.length) {
      const character = selector[index];
      if (character === '\\' && index + 1 < selector.length) {
        index += 2;
      } else if (quote !== null) {
        if (character === quote) quote = null;
        index++;
      } else if ((character === '"' || character === "'" || character === '`') && !ignoreTextQuote()) {
        quote = character;
        index++;
      } else if (character === '>' && selector[index + 1] === '>') {
        append();
        index += 2;
        start = index;
      } else {
        index++;
      }
    }
    append();
    return parts;
  }

  function parseText(body) {
    const raw = body.trim();
    if (raw.length > 1 && ((raw[0] === '"' && raw.at(-1) === '"') || (raw[0] === "'" && raw.at(-1) === "'"))) {
      return { value: raw.slice(1, -1).replace(/\\(.)/g, '$1'), exact: true };
    }
    return { value: raw, exact: false };
  }

  function textMatches(element, value, exact) {
    const actual = normalize(element.textContent);
    return exact ? actual === value : actual.toLowerCase().includes(value);
  }

  function queryTextBy(scope, matches) {
    const found = [];
    const seen = new Set();
    const remove = (element) => {
      if (!seen.delete(element)) return;
      const index = found.indexOf(element);
      if (index !== -1) found.splice(index, 1);
    };
    for (const element of withSelf(scope)) {
      if (ignored.has(element.tagName) || !matches(element)) continue;
      for (let ancestor = element.parentElement; ancestor; ancestor = ancestor.parentElement) {
        remove(ancestor);
        if (ancestor === scope) break;
      }
      if (!seen.has(element)) {
        seen.add(element);
        found.push(element);
      }
    }
    return found;
  }

  function queryText(scope, body) {
    const { value, exact } = parseText(body);
    const wanted = exact ? normalize(value) : fold(value);
    return queryTextBy(scope, (element) => textMatches(element, wanted, exact));
  }

  function queryTextIs(scope, body) {
    const { value } = parseText(body);
    const wanted = normalize(value);
    return queryTextBy(scope, (element) => normalize(element.textContent) === wanted);
  }

  function queryTextMatches(scope, body) {
    const raw = body.trim();
    let pattern;
    try {
      const slash = /^\/(.*)\/([dgimsuvy]*)$/.exec(raw);
      pattern = slash ? new RegExp(slash[1], slash[2]) : new RegExp(raw, 'i');
    } catch (error) {
      throw new Error(`invalid selector: text-matches=${body}: ${error.message}`);
    }
    return queryTextBy(scope, (element) => {
      pattern.lastIndex = 0;
      return pattern.test(normalize(element.textContent));
    });
  }

  function queryLabel(scope, body) {
    const { value, exact } = parseText(body);
    const wanted = exact ? normalize(value) : fold(value);
    return descendants(scope).filter((element) => {
      const actual = labelText(element);
      if (!actual) return false;
      return exact ? actual === wanted : actual.toLowerCase().includes(wanted);
    });
  }

  function queryAttributeText(scope, attribute, body) {
    const { value, exact } = parseText(body);
    const wanted = exact ? normalize(value) : fold(value);
    return descendants(scope).filter((element) => {
      const raw = element.getAttribute(attribute);
      if (raw === null) return false;
      const actual = normalize(raw);
      return exact ? actual === wanted : actual.toLowerCase().includes(wanted);
    });
  }

  function queryTestId(scope, body) {
    const { value } = parseText(body);
    const wanted = normalize(value);
    return descendants(scope).filter((element) =>
      ['data-testid', 'data-test', 'data-test-id'].some(
        (attribute) => normalize(element.getAttribute(attribute) || '') === wanted,
      ),
    );
  }

  function queryXpath(scope, body) {
    const expression = body.trim();
    if (!expression) throw new Error('xpath= needs an expression');
    const document = scope.ownerDocument || (scope.nodeType === 9 ? scope : globalThis.document);
    let snapshot;
    try {
      snapshot = document.evaluate(
        expression,
        scope,
        null,
        XPathResult.ORDERED_NODE_SNAPSHOT_TYPE,
        null,
      );
    } catch (error) {
      throw new Error(`invalid selector: xpath=${body}: ${error.message}`);
    }
    const found = [];
    for (let index = 0; index < snapshot.snapshotLength; index++) {
      const node = snapshot.snapshotItem(index);
      if (node && node.nodeType === 1) found.push(node);
    }
    return found;
  }

  function parseRole(body) {
    let index = 0;
    const skip = () => {
      while (index < body.length && /\s/.test(body[index])) index++;
    };
    const identifier = () => {
      skip();
      let value = '';
      while (index < body.length && /[A-Za-z0-9_-]/.test(body[index])) value += body[index++];
      return value;
    };
    const quoted = (quote) => {
      index++;
      let value = '';
      while (index < body.length && body[index] !== quote) {
        if (body[index] === '\\' && index + 1 < body.length) {
          value += body[index + 1];
          index += 2;
        } else {
          value += body[index++];
        }
      }
      if (body[index] !== quote) throw new Error(`invalid selector: role=${body}`);
      index++;
      return value;
    };
    const regex = () => {
      index++;
      let source = '';
      let inClass = false;
      while (index < body.length) {
        const character = body[index];
        if (character === '\\' && index + 1 < body.length) {
          source += character + body[index + 1];
          index += 2;
          continue;
        }
        if (character === '[') inClass = true;
        else if (character === ']') inClass = false;
        if (character === '/' && !inClass) break;
        source += character;
        index++;
      }
      if (body[index] !== '/') throw new Error(`invalid selector: role=${body}`);
      index++;
      let flags = '';
      while (index < body.length && /[dgimsuvy]/.test(body[index])) flags += body[index++];
      try {
        return new RegExp(source, flags);
      } catch (error) {
        throw new Error(`invalid selector: role=${body}: ${error.message}`);
      }
    };
    const role = identifier().toLowerCase();
    if (!role) throw new Error(`role selector needs a role: role=${body}`);
    const attributes = [];
    skip();
    while (index < body.length) {
      if (body[index] !== '[') throw new Error(`invalid selector: role=${body}`);
      index++;
      const name = identifier().toLowerCase();
      if (!name) throw new Error(`invalid role attribute in role=${body}`);
      skip();
      if (body[index] === ']') {
        index++;
        attributes.push({ name, op: 'truthy', value: true, caseSensitive: true });
        skip();
        continue;
      }
      let op = body[index++];
      if (op !== '=' && body[index] === '=') {
        op += body[index++];
      }
      if (!['=', '*=', '^=', '$=', '|=', '~='].includes(op)) {
        throw new Error(`invalid role operator in role=${body}`);
      }
      skip();
      let value;
      let caseSensitive = true;
      if (body[index] === '"' || body[index] === "'") {
        value = quoted(body[index]);
        skip();
        if (body[index] === 'i' || body[index] === 'I') {
          caseSensitive = false;
          index++;
        } else if (body[index] === 's' || body[index] === 'S') {
          index++;
        }
      } else if (body[index] === '/') {
        value = regex();
        if (op !== '=') throw new Error(`invalid selector: role=${body}`);
      } else {
        let raw = '';
        while (index < body.length && !/[\s\]]/.test(body[index])) raw += body[index++];
        if (raw === 'true') value = true;
        else if (raw === 'false') value = false;
        else value = raw;
      }
      skip();
      if (body[index] !== ']') throw new Error(`invalid selector: role=${body}`);
      index++;
      attributes.push({ name, op, value, caseSensitive });
      skip();
    }
    return { role, attributes };
  }

  function implicitRole(element) {
    const tag = element.tagName;
    if (tag === 'A' || tag === 'AREA') return element.hasAttribute('href') ? 'link' : '';
    if (tag === 'IMG') return element.getAttribute('alt') === '' ? 'presentation' : 'img';
    if (tag === 'INPUT') {
      const type = (element.getAttribute('type') || 'text').toLowerCase();
      if (type === 'button' || type === 'submit' || type === 'reset' || type === 'image') return 'button';
      if (type === 'checkbox') return 'checkbox';
      if (type === 'radio') return 'radio';
      if (type === 'range') return 'slider';
      if (type === 'number') return 'spinbutton';
      if (type === 'search') return 'searchbox';
      if (type === 'hidden' || type === 'file') return '';
      return 'textbox';
    }
    if (tag === 'SELECT') return element.multiple || element.size > 1 ? 'listbox' : 'combobox';
    if (tag === 'TEXTAREA') return 'textbox';
    if (tag === 'H1' || tag === 'H2' || tag === 'H3' || tag === 'H4' || tag === 'H5' || tag === 'H6') return 'heading';
    if (tag === 'SECTION') return accessibleName(element) ? 'region' : '';
    const roles = {
      ARTICLE: 'article', ASIDE: 'complementary', BLOCKQUOTE: 'blockquote', BUTTON: 'button',
      CAPTION: 'caption', CODE: 'code', DATALIST: 'listbox', DD: 'definition', DEL: 'deletion',
      DETAILS: 'group', DFN: 'term', DIALOG: 'dialog', DT: 'term', EM: 'emphasis', FIELDSET: 'group',
      FIGURE: 'figure', FOOTER: 'contentinfo', FORM: 'form', HEADER: 'banner', HR: 'separator',
      INS: 'insertion', LI: 'listitem', MAIN: 'main', MARK: 'mark', MATH: 'math', MENU: 'list',
      METER: 'meter', NAV: 'navigation', OL: 'list', OPTGROUP: 'group', OPTION: 'option',
      OUTPUT: 'status', P: 'paragraph', PROGRESS: 'progressbar', STRONG: 'strong', SUB: 'subscript',
      SUMMARY: 'button', SUP: 'superscript', TABLE: 'table', TBODY: 'rowgroup', TD: 'cell',
      TFOOT: 'rowgroup', TH: 'columnheader', THEAD: 'rowgroup', TIME: 'time', TR: 'row', UL: 'list',
    };
    return roles[tag] || '';
  }

  function roleOf(element) {
    const ax = axInfo(element);
    if (ax && typeof ax.role === 'string' && ax.role) return ax.role.toLowerCase();
    const explicit = (element.getAttribute('role') || '').toLowerCase().trim().split(/\s+/).find((role) => validRoles.has(role));
    return explicit || implicitRole(element);
  }

  function hiddenForAria(element) {
    if (ignored.has(element.tagName)) return true;
    for (let current = element; current && current.nodeType === 1; current = current.parentElement) {
      if (current.getAttribute('aria-hidden') === 'true' || current.hidden) return true;
      const style = getComputedStyle(current);
      if (style.display === 'none' || style.visibility === 'hidden') return true;
    }
    return false;
  }

  function textFromContents(element) {
    let text = '';
    for (const child of element.childNodes) {
      if (child.nodeType === 3) {
        text += child.nodeValue || '';
      } else if (child.nodeType === 1) {
        if (ignored.has(child.tagName) || child.getAttribute('aria-hidden') === 'true') continue;
        const style = getComputedStyle(child);
        if (style.display === 'none' || style.visibility === 'hidden') continue;
        if (child.tagName === 'IMG') text += ` ${child.getAttribute('alt') || ''} `;
        else text += ` ${textFromContents(child)} `;
      }
    }
    return text;
  }

  function labelsText(element) {
    if (!element.labels) return '';
    return [...element.labels].map((label) => textFromContents(label)).join(' ');
  }

  function accessibleName(element, visited = new Set(), includeHidden = false) {
    const ax = axInfo(element);
    if (ax && typeof ax.role === 'string' && ax.role) {
      if (!ax.ignored || ax.name || includeHidden) return normalize(ax.name || '');
    }
    if (visited.has(element)) return '';
    visited.add(element);
    const labelledBy = element.getAttribute('aria-labelledby');
    if (labelledBy) {
      const parts = [];
      for (const id of labelledBy.trim().split(/\s+/)) {
        if (!id) continue;
        const reference = document.getElementById(id);
        if (!reference) continue;
        const name = accessibleName(reference, new Set(visited), includeHidden);
        if (name) parts.push(name);
      }
      const joined = normalize(parts.join(' '));
      if (joined) return joined;
    }
    const ariaLabel = normalize(element.getAttribute('aria-label') || '');
    if (ariaLabel) return ariaLabel;
    const tag = element.tagName;
    if (tag === 'IMG' || tag === 'AREA') return normalize(element.getAttribute('alt') || '');
    if (tag === 'INPUT') {
      const type = (element.getAttribute('type') || 'text').toLowerCase();
      if (type === 'button' || type === 'submit' || type === 'reset') {
        const value = normalize(element.getAttribute('value') || '');
        if (value) return value;
        if (type === 'submit') return 'Submit';
        if (type === 'reset') return 'Reset';
      }
      if (type === 'image') return normalize(element.getAttribute('alt') || element.getAttribute('value') || '');
      const fromLabels = normalize(labelsText(element));
      if (fromLabels) return fromLabels;
      const placeholder = normalize(element.getAttribute('placeholder') || '');
      if (placeholder) return placeholder;
      return normalize(element.getAttribute('title') || '');
    }
    if (tag === 'TEXTAREA' || tag === 'SELECT') {
      const fromLabels = normalize(labelsText(element));
      if (fromLabels) return fromLabels;
      return normalize(element.getAttribute('placeholder') || element.getAttribute('title') || '');
    }
    if (tag === 'FIELDSET') {
      const legend = element.querySelector(':scope > legend');
      if (legend) return normalize(textFromContents(legend));
    }
    if (tag === 'TABLE') {
      const caption = element.querySelector(':scope > caption');
      if (caption) return normalize(textFromContents(caption));
    }
    const contents = normalize(textFromContents(element));
    if (contents) return contents;
    return normalize(element.getAttribute('title') || '');
  }

  function ariaTriState(element, name) {
    const ax = axInfo(element);
    if (ax && ax.properties && name in ax.properties) {
      const value = ax.properties[name];
      const folded = String(value).toLowerCase().trim();
      if (folded === 'true') return true;
      if (folded === 'false') return false;
      if (folded === 'mixed') return 'mixed';
    }
    const raw = element.getAttribute(`aria-${name}`);
    if (raw === null) return undefined;
    const value = raw.toLowerCase().trim();
    if (value === 'true') return true;
    if (value === 'false') return false;
    if (value === 'mixed') return 'mixed';
    return undefined;
  }

  function stateOf(element, name) {
    const ax = axInfo(element);
    if (ax && ax.properties && name in ax.properties) {
      const value = ax.properties[name];
      const folded = String(value).toLowerCase().trim();
      if (name === 'checked' || name === 'pressed' || name === 'selected' || name === 'expanded') {
        if (folded === 'true') return true;
        if (folded === 'false') return false;
        if (folded === 'mixed') return 'mixed';
      } else if (name === 'disabled') {
        return value === true || folded === 'true';
      } else if (name === 'level') {
        const level = Number(value);
        if (Number.isFinite(level)) return level;
      }
    }
    if (name === 'checked') {
      const aria = ariaTriState(element, 'checked');
      if (aria !== undefined) return aria;
      if (element.tagName === 'INPUT' && (element.type === 'checkbox' || element.type === 'radio')) return element.checked;
      return undefined;
    }
    if (name === 'pressed') return ariaTriState(element, 'pressed');
    if (name === 'expanded') return ariaTriState(element, 'expanded');
    if (name === 'selected') {
      const aria = ariaTriState(element, 'selected');
      if (aria !== undefined) return aria;
      if (element.tagName === 'OPTION') return element.selected;
      return undefined;
    }
    if (name === 'disabled') {
      if (element.getAttribute('aria-disabled')?.toLowerCase() === 'true') return true;
      if ('disabled' in element && element.disabled === true) return true;
      return false;
    }
    if (name === 'level') {
      const aria = element.getAttribute('aria-level');
      if (aria !== null && aria.trim() !== '') {
        const level = Number(aria);
        if (Number.isFinite(level)) return level;
      }
      const match = /^H([1-6])$/.exec(element.tagName);
      return match ? Number(match[1]) : undefined;
    }
    return undefined;
  }

  function nameMatches(actual, attribute) {
    const name = normalize(actual);
    if (attribute.value instanceof RegExp) {
      attribute.value.lastIndex = 0;
      return attribute.value.test(name);
    }
    let wanted = normalize(String(attribute.value));
    let compared = name;
    if (!attribute.caseSensitive) {
      wanted = wanted.toLowerCase();
      compared = compared.toLowerCase();
    }
    switch (attribute.op) {
      case '=': return compared === wanted;
      case '*=': return compared.includes(wanted);
      case '^=': return compared.startsWith(wanted);
      case '$=': return compared.endsWith(wanted);
      case '~=': return compared.split(' ').includes(wanted);
      case '|=': return compared === wanted || compared.startsWith(`${wanted}-`);
      default: return false;
    }
  }

  function queryRole(scope, body) {
    const parsed = parseRole(body);
    const options = { includeHidden: false };
    for (const attribute of parsed.attributes) {
      if (attribute.name === 'name') {
        if (attribute.op === 'truthy') throw new Error(`role name needs a value: role=${body}`);
        options.name = attribute;
      } else if (attribute.name === 'level') {
        const level = typeof attribute.value === 'string' ? Number(attribute.value) : attribute.value;
        if (!Number.isFinite(level)) throw new Error(`role level must be a number: role=${body}`);
        options.level = level;
      } else if (attribute.name === 'include-hidden') {
        options.includeHidden = attribute.op === 'truthy' ? true : attribute.value === true;
      } else if (['checked', 'pressed', 'selected', 'expanded', 'disabled'].includes(attribute.name)) {
        options[attribute.name] = attribute.op === 'truthy' ? true : attribute.value;
      } else {
        throw new Error(`unknown role attribute ${attribute.name}: role=${body}`);
      }
    }
    const result = [];
    for (const element of descendants(scope)) {
      if (roleOf(element) !== parsed.role) continue;
      if (!options.includeHidden && hiddenForAria(element)) continue;
      let matched = true;
      for (const state of ['checked', 'pressed', 'selected', 'expanded', 'disabled']) {
        if (state in options && stateOf(element, state) !== options[state]) {
          matched = false;
          break;
        }
      }
      if (!matched) continue;
      if ('level' in options && stateOf(element, 'level') !== options.level) continue;
      if (options.name && !nameMatches(accessibleName(element, new Set(), options.includeHidden), options.name)) continue;
      result.push(element);
    }
    return result;
  }

  function byAttribute(scope, attribute, value) {
    return descendants(scope).filter((element) => element.getAttribute(attribute) === value);
  }

  function queryPart(part, scope) {
    if (part.name === 'css') return queryCss(scope, part.body);
    if (part.name === 'text') return queryText(scope, part.body);
    if (part.name === 'text-is') return queryTextIs(scope, part.body);
    if (part.name === 'text-matches') return queryTextMatches(scope, part.body);
    if (part.name === 'has-text') return queryText(scope, part.body);
    if (part.name === 'role') return queryRole(scope, part.body);
    if (part.name === 'label') return queryLabel(scope, part.body);
    if (part.name === 'placeholder') return queryAttributeText(scope, 'placeholder', part.body);
    if (part.name === 'alt') return queryAttributeText(scope, 'alt', part.body);
    if (part.name === 'title') return queryAttributeText(scope, 'title', part.body);
    if (part.name === 'testid' || part.name === 'test-id') return queryTestId(scope, part.body);
    if (part.name === 'xpath') return queryXpath(scope, part.body);
    if (part.name === 'id') return byAttribute(scope, 'id', part.body.trim());
    if (part.name === 'data-test' || part.name === 'data-testid' || part.name === 'data-test-id') {
      return byAttribute(scope, part.name, part.body.trim());
    }
    throw new Error(`native CDP selector does not support ${part.name}=`);
  }

  const select = (selector) => {
    const parts = splitSelector(selector);
    let current = [document];
    for (const part of parts) {
      const next = [];
      const seen = new Set();
      for (const scope of current) {
        for (const element of queryPart(part, scope)) {
          if (seen.has(element)) continue;
          seen.add(element);
          next.push(element);
        }
      }
      current = next;
      if (current.length === 0) break;
    }
    return current;
  };
  select.a11y = {
    ignored,
    validRoles,
    normalize,
    fold,
    axInfo,
    roleOf,
    implicitRole,
    hiddenForAria,
    textFromContents,
    labelsText,
    labelText,
    accessibleName,
    stateOf,
    parseRole,
    parsePart,
    splitSelector,
    queryPart,
  };
  return select;
})();
