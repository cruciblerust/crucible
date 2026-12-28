const __crucibleA11y = ((select) => {
  const {
    normalize,
    validRoles,
    roleOf,
    accessibleName,
    hiddenForAria,
    stateOf,
  } = select.a11y;

  const ignoredTags = new Set(['SCRIPT', 'STYLE', 'NOSCRIPT', 'TEMPLATE', 'HEAD', 'META', 'LINK', 'TITLE']);
  const focusableSelector = [
    'a[href]', 'area[href]', 'button', 'input:not([type="hidden"])', 'select', 'textarea',
    'iframe', 'summary', '[tabindex]', '[contenteditable="true"]', 'audio[controls]', 'video[controls]',
  ].join(',');
  const interactiveSelector = [
    'a[href]', 'button', 'input:not([type="hidden"])', 'select', 'textarea', 'summary',
    '[role="button"]', '[role="link"]', '[role="checkbox"]', '[role="radio"]', '[role="switch"]',
    '[role="tab"]', '[role="menuitem"]', '[role="option"]',
  ].join(',');
  const referenceAttributes = [
    'aria-labelledby', 'aria-describedby', 'aria-controls', 'aria-owns', 'aria-activedescendant',
    'aria-details', 'aria-errormessage', 'aria-flowto',
  ];
  const enumeratedAttributes = {
    'aria-hidden': ['true', 'false'],
    'aria-expanded': ['true', 'false', 'undefined'],
    'aria-selected': ['true', 'false', 'undefined'],
    'aria-checked': ['true', 'false', 'mixed', 'undefined'],
    'aria-pressed': ['true', 'false', 'mixed', 'undefined'],
    'aria-live': ['off', 'polite', 'assertive'],
    'aria-invalid': ['true', 'false', 'grammar', 'spelling'],
    'aria-current': ['true', 'false', 'page', 'step', 'location', 'date', 'time', ''],
  };

  function cssEscape(value) {
    if (typeof CSS !== 'undefined' && typeof CSS.escape === 'function') return CSS.escape(value);
    return String(value).replace(/[^a-zA-Z0-9_-]/g, (character) => `\\${character}`);
  }

  function selectorFor(element) {
    if (!(element instanceof Element)) return '';
    if (element.id) return `#${cssEscape(element.id)}`;
    const test = element.getAttribute('data-test');
    if (test) return `[data-test="${String(test).replace(/"/g, '\\"')}"]`;
    const parts = [];
    let current = element;
    while (current && current.nodeType === 1 && current !== document.documentElement && parts.length < 6) {
      let index = 1;
      let sibling = current;
      while ((sibling = sibling.previousElementSibling)) {
        if (sibling.tagName === current.tagName) index++;
      }
      parts.unshift(`${current.tagName.toLowerCase()}:nth-of-type(${index})`);
      if (current === document.body) break;
      current = current.parentElement;
    }
    return parts.join(' > ');
  }

  function isRendered(element) {
    if (!(element instanceof Element) || ignoredTags.has(element.tagName)) return false;
    const style = getComputedStyle(element);
    if (style.display === 'none' || style.visibility === 'hidden' || style.visibility === 'collapse') return false;
    return element.getClientRects().length > 0;
  }

  function ariaHiddenByAncestor(element) {
    for (let current = element; current && current.nodeType === 1; current = current.parentElement) {
      if (current.getAttribute('aria-hidden') === 'true') return true;
    }
    return false;
  }

  function inertByAncestor(element) {
    return !!(element.closest && element.closest('[inert]'));
  }

  function visibleForAudit(element) {
    return isRendered(element) && !ariaHiddenByAncestor(element) && !inertByAncestor(element);
  }

  function matchesFocusable(element) {
    return element instanceof Element && element.matches(focusableSelector);
  }

  function isFocusable(element) {
    if (!(element instanceof Element) || !matchesFocusable(element)) return false;
    if (element.disabled === true) return false;
    if (element.getAttribute('tabindex') === '-1') return false;
    if (inertByAncestor(element)) return false;
    return isRendered(element);
  }

  function textOfElement(element) {
    return normalize(element.textContent || '');
  }

  function parseColor(value) {
    if (typeof value !== 'string') return null;
    const normalized = value.trim().toLowerCase();
    if (!normalized) return null;
    if (normalized === 'transparent') return { r: 0, g: 0, b: 0, a: 0 };
    if (normalized === 'white') return { r: 255, g: 255, b: 255, a: 1 };
    if (normalized === 'black') return { r: 0, g: 0, b: 0, a: 1 };
    let match = /^rgba?\(([^)]+)\)$/.exec(normalized);
    if (match) {
      const body = match[1].trim();
      let parts;
      if (body.includes(',')) {
        parts = body.split(',').map((part) => part.trim());
      } else {
        const slash = body.split('/');
        const left = slash[0].trim().split(/\s+/);
        parts = slash[1] === undefined ? left : [...left, slash[1].trim()];
      }
      if (parts.length >= 3) {
        const numbers = parts.slice(0, 3).map((part) => Number.parseFloat(part));
        if (numbers.every(Number.isFinite)) {
          const alpha = parts.length > 3 ? Number.parseFloat(parts[3]) : 1;
          return { r: numbers[0], g: numbers[1], b: numbers[2], a: Number.isFinite(alpha) ? alpha : 1 };
        }
      }
    }
    match = /^color\(srgb\s+([^)]+)\)$/.exec(normalized);
    if (match) {
      const slash = match[1].split('/');
      const channels = slash[0].trim().split(/\s+/).map((part) => Number.parseFloat(part));
      if (channels.length === 3 && channels.every(Number.isFinite)) {
        const alpha = slash[1] === undefined ? 1 : Number.parseFloat(slash[1]);
        return {
          r: Math.max(0, Math.min(255, channels[0] * 255)),
          g: Math.max(0, Math.min(255, channels[1] * 255)),
          b: Math.max(0, Math.min(255, channels[2] * 255)),
          a: Number.isFinite(alpha) ? alpha : 1,
        };
      }
    }
    return null;
  }

  function composite(foreground, background) {
    const alpha = foreground.a === undefined ? 1 : foreground.a;
    return {
      r: foreground.r * alpha + background.r * (1 - alpha),
      g: foreground.g * alpha + background.g * (1 - alpha),
      b: foreground.b * alpha + background.b * (1 - alpha),
      a: 1,
    };
  }

  function luminance(color) {
    const channel = (value) => {
      const scaled = value / 255;
      return scaled <= 0.03928 ? scaled / 12.92 : ((scaled + 0.055) / 1.055) ** 2.4;
    };
    return 0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b);
  }

  function contrastRatio(foreground, background) {
    const first = luminance(foreground);
    const second = luminance(background);
    const lighter = Math.max(first, second);
    const darker = Math.min(first, second);
    return (lighter + 0.05) / (darker + 0.05);
  }

  function colorsOf(element) {
    let layers = [];
    let hasImage = false;
    let opacity = 1;
    for (let current = element; current && current.nodeType === 1; current = current.parentElement) {
      const style = getComputedStyle(current);
      if (style.backgroundImage && style.backgroundImage !== 'none') hasImage = true;
      const background = parseColor(style.backgroundColor);
      if (background && background.a > 0) layers.push(background);
      const currentOpacity = Number.parseFloat(style.opacity);
      if (Number.isFinite(currentOpacity)) opacity *= currentOpacity;
      if (current === document.documentElement) break;
    }
    let background = { r: 255, g: 255, b: 255, a: 1 };
    for (let index = layers.length - 1; index >= 0; index--) {
      background = composite(layers[index], background);
    }
    const style = getComputedStyle(element);
    let foreground = parseColor(style.color);
    if (foreground) {
      foreground = composite({ ...foreground, a: (foreground.a === undefined ? 1 : foreground.a) * opacity }, background);
    }
    return { foreground, background, hasImage, style };
  }

  function hasDirectText(element) {
    for (const node of element.childNodes) {
      if (node.nodeType === 3 && normalize(node.nodeValue)) return true;
    }
    return false;
  }

  function audit(options = {}) {
    const include = Array.isArray(options.rules) ? options.rules : [];
    const exclude = Array.isArray(options.exclude) ? options.exclude : [];
    const enabled = (id) => (include.length === 0 || include.includes(id)) && !exclude.includes(id);
    const violations = [];
    const incomplete = [];
    const seen = new Set();

    function report(rule, impact, wcag, element, message, status = 'violation') {
      const selector = selectorFor(element);
      const key = `${rule}|${status}|${selector}|${message}`;
      if (seen.has(key)) return;
      seen.add(key);
      const entry = {
        id: rule,
        impact,
        wcag,
        selector,
        html: element && typeof element.outerHTML === 'string' ? element.outerHTML.slice(0, 240) : '',
        message,
      };
      (status === 'incomplete' ? incomplete : violations).push(entry);
    }

    if (enabled('html-has-lang')) {
      const lang = document.documentElement.getAttribute('lang');
      if (!lang || !normalize(lang)) {
        report('html-has-lang', 'serious', ['3.1.1'], document.documentElement, 'The <html> element has no lang attribute.');
      }
    }

    if (enabled('html-lang-valid')) {
      const lang = document.documentElement.getAttribute('lang');
      if (lang && normalize(lang)) {
        try {
          Intl.getCanonicalLocales(lang);
        } catch (error) {
          report('html-lang-valid', 'moderate', ['3.1.1'], document.documentElement, `The lang value "${lang}" is not a valid language tag.`);
        }
      }
    }

    if (enabled('meta-viewport')) {
      for (const meta of document.querySelectorAll('meta[name="viewport" i]')) {
        const content = meta.getAttribute('content') || '';
        const maximum = /maximum-scale\s*=\s*([^,\s]+)/i.exec(content);
        const scalable = /user-scalable\s*=\s*([^,\s]+)/i.exec(content);
        const blocked = (maximum && Number.parseFloat(maximum[1]) < 2)
          || (scalable && /^(no|0)$/i.test(scalable[1]));
        if (blocked) {
          report('meta-viewport', 'serious', ['1.4.4'], meta, 'The viewport disables or limits user zoom.');
        }
      }
    }

    if (enabled('image-alt')) {
      for (const image of document.querySelectorAll('img')) {
        if (!visibleForAudit(image)) continue;
        const role = (image.getAttribute('role') || '').toLowerCase();
        if (role === 'presentation' || role === 'none' || image.getAttribute('aria-hidden') === 'true') continue;
        if (!image.hasAttribute('alt')) {
          report('image-alt', 'critical', ['1.1.1'], image, 'The image has no alt attribute.');
        }
      }
      for (const input of document.querySelectorAll('input[type="image"]')) {
        if (!visibleForAudit(input)) continue;
        if (!normalize(input.getAttribute('alt')) && !normalize(input.getAttribute('aria-label')) && !normalize(input.getAttribute('aria-labelledby'))) {
          report('image-alt', 'critical', ['1.1.1'], input, 'The image input has no alt text.');
        }
      }
    }

    if (enabled('role-img-alt')) {
      for (const element of document.querySelectorAll('[role]')) {
        if (!visibleForAudit(element)) continue;
        const roles = (element.getAttribute('role') || '').toLowerCase().trim().split(/\s+/);
        if (!roles.includes('img')) continue;
        if (!normalize(accessibleName(element))) {
          report('role-img-alt', 'serious', ['1.1.1'], element, 'An element with role="img" has no accessible name.');
        }
      }
    }

    if (enabled('button-name')) {
      for (const element of document.querySelectorAll('button, input[type="button"], input[type="submit"], input[type="reset"], [role="button"]')) {
        if (!visibleForAudit(element)) continue;
        if (!normalize(accessibleName(element))) {
          report('button-name', 'critical', ['4.1.2'], element, 'The button has no accessible name.');
        }
      }
    }

    if (enabled('link-name')) {
      for (const element of document.querySelectorAll('a[href], area[href], [role="link"]')) {
        if (!visibleForAudit(element)) continue;
        if (!normalize(accessibleName(element))) {
          report('link-name', 'serious', ['4.1.2', '2.4.4'], element, 'The link has no accessible name.');
        }
      }
    }

    if (enabled('label')) {
      for (const element of document.querySelectorAll('input:not([type="hidden"]):not([type="button"]):not([type="submit"]):not([type="reset"]):not([type="image"]), select, textarea')) {
        if (!visibleForAudit(element)) continue;
        const labels = element.labels ? [...element.labels] : [];
        const labelText = labels.map((label) => normalize(label.textContent) || normalize(label.querySelector('img[alt]')?.getAttribute('alt'))).join(' ').trim();
        const labelledBy = (element.getAttribute('aria-labelledby') || '').trim().split(/\s+/).filter(Boolean).some((id) => document.getElementById(id));
        const hasLabel = labelText !== ''
          || normalize(element.getAttribute('aria-label')) !== ''
          || labelledBy
          || normalize(element.getAttribute('title')) !== '';
        if (!hasLabel) {
          report('label', 'critical', ['4.1.2', '3.3.2'], element, 'The form field has no label.');
        }
      }
    }

    if (enabled('aria-valid-role')) {
      for (const element of document.querySelectorAll('[role]')) {
        const raw = (element.getAttribute('role') || '').trim();
        const roles = raw.toLowerCase().split(/\s+/).filter(Boolean);
        if (roles.length === 0 || roles.some((role) => !validRoles.has(role))) {
          report('aria-valid-role', 'serious', ['4.1.2'], element, `The role value "${raw}" is not a valid ARIA role.`);
        }
      }
    }

    if (enabled('aria-valid-attr-value')) {
      for (const element of document.querySelectorAll('*')) {
        for (const attribute of referenceAttributes) {
          if (!element.hasAttribute(attribute)) continue;
          const ids = (element.getAttribute(attribute) || '').trim().split(/\s+/).filter(Boolean);
          const missing = ids.filter((id) => !document.getElementById(id));
          if (ids.length === 0 || missing.length > 0) {
            report('aria-valid-attr-value', 'serious', ['4.1.2'], element, missing.length > 0
              ? `${attribute} references missing id(s): ${missing.join(', ')}.`
              : `${attribute} is empty.`);
          }
        }
        for (const [attribute, allowed] of Object.entries(enumeratedAttributes)) {
          if (!element.hasAttribute(attribute)) continue;
          const value = normalize(element.getAttribute(attribute)).toLowerCase();
          if (!allowed.includes(value)) {
            report('aria-valid-attr-value', 'serious', ['4.1.2'], element, `${attribute} has the invalid value "${value}".`);
          }
        }
      }
    }

    if (enabled('aria-hidden-focus')) {
      for (const container of document.querySelectorAll('[aria-hidden="true"]')) {
        if (!isRendered(container) && container !== document.body) continue;
        const candidates = [];
        if (matchesFocusable(container)) candidates.push(container);
        for (const candidate of container.querySelectorAll(focusableSelector)) candidates.push(candidate);
        const seenCandidates = new Set();
        for (const candidate of candidates) {
          if (seenCandidates.has(candidate)) continue;
          seenCandidates.add(candidate);
          if (!isFocusable(candidate)) continue;
          report('aria-hidden-focus', 'serious', ['2.1.1', '4.1.2'], candidate, 'The element is focusable but hidden from assistive technology with aria-hidden="true".');
        }
      }
    }

    if (enabled('duplicate-id')) {
      const ids = new Map();
      for (const element of document.querySelectorAll('[id]')) {
        const id = element.getAttribute('id');
        if (!id) continue;
        const list = ids.get(id) || [];
        list.push(element);
        ids.set(id, list);
      }
      for (const [id, elements] of ids) {
        if (elements.length > 1) {
          report('duplicate-id', 'moderate', ['4.1.1'], elements[1], `The id "${id}" is used ${elements.length} times.`);
        }
      }
    }

    if (enabled('nested-interactive')) {
      const reported = new Set();
      for (const ancestor of document.querySelectorAll(interactiveSelector)) {
        if (!visibleForAudit(ancestor)) continue;
        for (const descendant of ancestor.querySelectorAll(interactiveSelector)) {
          if (descendant === ancestor || reported.has(descendant)) continue;
          if (!visibleForAudit(descendant)) continue;
          reported.add(descendant);
          report('nested-interactive', 'serious', ['4.1.2'], descendant, 'The interactive control is nested inside another interactive control.');
        }
      }
    }

    function headingLevel(element) {
      const match = /^H([1-6])$/.exec(element.tagName);
      if (match) return Number(match[1]);
      const level = Number(element.getAttribute('aria-level'));
      return Number.isFinite(level) && level > 0 ? level : 2;
    }

    if (enabled('heading-order')) {
      let previous = 0;
      for (const heading of document.querySelectorAll('h1, h2, h3, h4, h5, h6, [role="heading"]')) {
        if (!visibleForAudit(heading)) continue;
        const level = headingLevel(heading);
        if (previous > 0 && level > previous + 1) {
          report('heading-order', 'moderate', ['1.3.1', '2.4.6'], heading, `The heading level jumps from ${previous} to ${level}.`);
        }
        previous = level;
      }
    }

    if (enabled('empty-heading')) {
      for (const heading of document.querySelectorAll('h1, h2, h3, h4, h5, h6, [role="heading"]')) {
        if (!visibleForAudit(heading)) continue;
        if (!normalize(accessibleName(heading))) {
          report('empty-heading', 'moderate', ['1.3.1', '2.4.6'], heading, 'The heading has no text.');
        }
      }
    }

    if (enabled('dialog-name')) {
      for (const dialog of document.querySelectorAll('dialog, [role="dialog"], [role="alertdialog"]')) {
        if (!visibleForAudit(dialog)) continue;
        if (!normalize(accessibleName(dialog))) {
          report('dialog-name', 'serious', ['4.1.2'], dialog, 'The dialog has no accessible name.');
        }
      }
    }

    if (enabled('frame-title')) {
      for (const frame of document.querySelectorAll('iframe, frame')) {
        if (!visibleForAudit(frame)) continue;
        if (!normalize(accessibleName(frame))) {
          report('frame-title', 'serious', ['4.1.2', '2.4.1'], frame, 'The frame has no title or accessible name.');
        }
      }
    }

    if (enabled('landmark-one-main')) {
      const mains = [...document.querySelectorAll('main, [role="main"]')].filter((element) => visibleForAudit(element));
      for (const main of mains.slice(1)) {
        report('landmark-one-main', 'moderate', ['1.3.1'], main, 'The page has more than one main landmark.');
      }
    }

    if (enabled('positive-tabindex')) {
      for (const element of document.querySelectorAll('[tabindex]')) {
        if (!visibleForAudit(element)) continue;
        const tabindex = Number.parseInt(element.getAttribute('tabindex') ?? '', 10);
        if (Number.isFinite(tabindex) && tabindex > 0) {
          report('positive-tabindex', 'moderate', ['2.4.3'], element, 'A positive tabindex interrupts the natural keyboard order.');
        }
      }
    }

    if (enabled('color-contrast')) {
      const candidates = [document.body, ...document.body.querySelectorAll('*')];
      for (const element of candidates) {
        if (!(element instanceof Element) || ignoredTags.has(element.tagName)) continue;
        if (!hasDirectText(element)) continue;
        if (!isRendered(element) || ariaHiddenByAncestor(element) || inertByAncestor(element)) continue;
        if (element.closest && element.closest('svg')) continue;
        if (element.closest && element.closest('[disabled], [aria-disabled="true"]')) continue;
        const { foreground, background, hasImage, style } = colorsOf(element);
        if (!foreground) {
          report('color-contrast', 'moderate', ['1.4.3'], element, 'Could not determine the text colour.', 'incomplete');
          continue;
        }
        if (hasImage) {
          report('color-contrast', 'moderate', ['1.4.3'], element, 'The background has an image or gradient; contrast needs manual review.', 'incomplete');
          continue;
        }
        const ratio = contrastRatio(foreground, background);
        const fontSize = Number.parseFloat(style.fontSize);
        const weightValue = style.fontWeight === 'bold' ? 700 : Number.parseInt(style.fontWeight, 10);
        const large = fontSize >= 24 || (fontSize >= 18.66 && weightValue >= 700);
        const required = large ? 3 : 4.5;
        if (ratio + 0.005 < required) {
          report('color-contrast', 'serious', ['1.4.3'], element, `Contrast ratio ${ratio.toFixed(2)} is below the ${required} required for this text.`);
        }
      }
    }

    return { violations, incomplete };
  }

  function explicitName(element) {
    const labelledby = (element.getAttribute('aria-labelledby') || '').trim().split(/\s+/).filter(Boolean);
    if (labelledby.length > 0) {
      const joined = labelledby.map((id) => document.getElementById(id)).filter(Boolean).map((reference) => normalize(reference.textContent)).filter(Boolean).join(' ');
      if (joined) return normalize(joined);
    }
    return normalize(element.getAttribute('aria-label')) || normalize(element.getAttribute('title'));
  }

  function fallbackName(element, role) {
    const explicit = explicitName(element);
    if (explicit) return explicit;
    if (['button', 'link', 'heading', 'paragraph', 'textbox', 'searchbox', 'combobox', 'checkbox', 'radio', 'switch', 'tab', 'menuitem', 'option', 'cell', 'columnheader', 'rowheader'].includes(role)) {
      return normalize(accessibleName(element));
    }
    return '';
  }

  function fallbackProperties(element) {
    const properties = {};
    for (const state of ['checked', 'disabled', 'expanded', 'selected', 'pressed']) {
      const value = stateOf(element, state);
      if (value !== undefined) properties[state] = value;
    }
    if (roleOf(element) === 'heading') {
      const level = stateOf(element, 'level');
      if (level !== undefined) properties.level = level;
    }
    return properties;
  }

  function fallbackNode(element) {
    if (!visibleForAudit(element)) return [];
    const role = roleOf(element);
    const children = [];
    for (const child of element.children) children.push(...fallbackNode(child));
    if (!role || role === 'generic' || role === 'none' || role === 'presentation') return children;
    const name = fallbackName(element, role);
    if (role === 'text') return [{ role, name, description: '', properties: {}, children: [] }];
    const node = { role, name, description: '', properties: fallbackProperties(element), children };
    if (children.length === 0 && !name) return [];
    return [node];
  }

  function fallbackTree() {
    const children = [];
    if (document.body) {
      for (const child of document.body.children) children.push(...fallbackNode(child));
      if (normalize(document.body.textContent) && children.length === 0) {
        children.push({ role: 'paragraph', name: normalize(document.body.textContent), description: '', properties: {}, children: [] });
      }
    }
    return { role: 'RootWebArea', name: normalize(document.title), description: '', properties: {}, children };
  }

  function renderNode(node, depth, lines) {
    const role = String(node.role || '').toLowerCase();
    if (!role) return;
    const textChildren = (node.children || []).filter((child) => String(child.role || '').toLowerCase() === 'text');
    const elementChildren = (node.children || []).filter((child) => String(child.role || '').toLowerCase() !== 'text');
    let name = normalize(node.name || '');
    if (!name && textChildren.length > 0) name = normalize(textChildren.map((child) => child.name || '').join(' '));
    let line = `${'  '.repeat(depth)}- ${role}`;
    if (name) line += ` "${name.replace(/\\/g, '\\\\').replace(/"/g, '\\"')}"`;
    const properties = node.properties || {};
    for (const state of ['checked', 'pressed', 'selected', 'expanded', 'disabled']) {
      const value = properties[state];
      if (value === true || String(value).toLowerCase() === 'true') line += ` [${state}]`;
      else if (value === 'mixed' || String(value).toLowerCase() === 'mixed') line += ` [${state}=mixed]`;
      else if (value === false && state === 'checked') line += ` [${state}=false]`;
    }
    if (role === 'heading' && properties.level !== undefined) line += ` [level=${properties.level}]`;
    if (elementChildren.length > 0) {
      line += ':';
      lines.push(line);
      for (const child of elementChildren) renderNode(child, depth + 1, lines);
    } else {
      lines.push(line);
    }
  }

  function renderSnapshot(tree) {
    const lines = [];
    for (const child of tree.children || []) renderNode(child, 0, lines);
    return lines.join('\n');
  }

  return { audit, fallbackTree, renderSnapshot };
})(__crucibleSelect);

const __crucibleAudit = (options = {}) => __crucibleA11y.audit(options);
const __crucibleFallbackTree = () => __crucibleA11y.fallbackTree();
const __crucibleFallbackSnapshot = () => __crucibleA11y.renderSnapshot(__crucibleA11y.fallbackTree());
