// Module mocking (`vi.mock`, `vi.hoisted`, `vi.doMock`, `vi.unmock`,
// `vi.importActual`, `vi.importMock`) and the source transform that makes
// static imports mock-aware.
//
// A test module's top-level `vi.hoisted(...)` declarations and `vi.mock(...)`
// calls move to a virtual setup module imported before the test's other
// imports. Every static import in a project module becomes an import from a
// tiny virtual wrapper: the wrapper asks the per-file mock registry for a
// factory, and falls back to a dynamic import of the real module when the
// specifier was not mocked. The transform keeps line counts intact.
import { existsSync, statSync } from 'node:fs';
import { dirname, isAbsolute, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { vi } from './vi.mjs';

const RUNTIME = Symbol.for('crucible.js.mocks');
const runtime = (globalThis[RUNTIME] ??= {
  entries: new Map(),
  modules: new Map(),
  importer: null,
  aliases: [],
  aliasRoot: process.cwd(),
});

export function setImporter(url) {
  runtime.importer = url;
}

/** Normalize a Vite/Vitest `alias` option to `{ find, replacement }` entries. */
export function aliasEntries(alias, root) {
  if (!alias) return [];
  const resolveReplacement = (replacement) =>
    typeof replacement === 'string' && replacement.startsWith('.') ? resolve(root, replacement) : replacement;
  if (Array.isArray(alias)) {
    return alias.map((entry) => ({
      find: entry.find,
      replacement: resolveReplacement(entry.replacement),
    }));
  }
  if (typeof alias === 'object') {
    return Object.entries(alias).map(([find, replacement]) => ({
      find,
      replacement: resolveReplacement(replacement),
    }));
  }
  return [];
}

export function applyAliases(specifier, entries = runtime.aliases) {
  for (const entry of entries) {
    if (typeof entry.find === 'string' && (specifier === entry.find || specifier.startsWith(`${entry.find}/`))) {
      return specifier.replace(entry.find, entry.replacement);
    }
    if (entry.find instanceof RegExp && entry.find.test(specifier)) {
      return specifier.replace(entry.find, entry.replacement);
    }
  }
  return specifier;
}

export function setAliasConfig(root, alias) {
  runtime.aliasRoot = root;
  runtime.aliases = aliasEntries(alias, root);
}

export function resetMocks() {
  runtime.entries.clear();
  runtime.modules.clear();
}

/** Resolve `specifier` from `importer` to a key shared by `vi.mock` and imports. */
export function canonicalKey(specifier, importer) {
  specifier = applyAliases(specifier);
  if (specifier.startsWith('file://')) return specifier;
  if (isAbsolute(specifier) || specifier.startsWith('.') || specifier.startsWith('../')) {
    const base = importer && importer.startsWith('file:') ? dirname(fileURLToPath(importer)) : process.cwd();
    let path = resolve(base, specifier);
    if (!existsSync(path)) {
      if (path.endsWith('.js')) path = tryExtensions(path.slice(0, -3));
      else if (path.endsWith('.mjs')) path = tryExtensions(path.slice(0, -4), ['.mts', '.mjs']);
      else if (path.endsWith('.cjs')) path = tryExtensions(path.slice(0, -4), ['.cts', '.cjs']);
      else path = tryExtensions(path);
    } else {
      try {
        if (statSync(path).isDirectory()) path = tryExtensions(join(path, 'index'));
      } catch {}
    }
    return pathToFileURL(path).href;
  }
  return `bare:${specifier}`;
}

function tryExtensions(stem, extensions = ['.ts', '.tsx', '.js', '.mjs', '.jsx', '.json']) {
  for (const extension of extensions) {
    const candidate = `${stem}${extension}`;
    if (existsSync(candidate)) return candidate;
  }
  return stem;
}

export function registerMock(specifier, factory, importer = runtime.importer) {
  const key = canonicalKey(specifier, importer);
  runtime.entries.set(key, {
    key,
    specifier,
    factory: typeof factory === 'function' ? factory : null,
    module: null,
  });
  runtime.modules.delete(key);
}

export function unmock(specifier, importer = runtime.importer) {
  const key = canonicalKey(specifier, importer);
  runtime.entries.delete(key);
  runtime.modules.delete(key);
}

export function resetModules() {
  runtime.modules.clear();
  for (const entry of runtime.entries.values()) entry.module = null;
}

export function entryFor(specifier, importer) {
  return runtime.entries.get(canonicalKey(specifier, importer));
}

function autoMock(actual) {
  const out = {};
  for (const [key, value] of Object.entries(actual)) {
    if (typeof value === 'function') {
      const mock = vi.fn();
      mock.mockName?.(key);
      out[key] = mock;
    } else {
      out[key] = value;
    }
  }
  return out;
}

export async function evaluateEntry(entry, loadActual) {
  if (!entry.module) {
    entry.module = Promise.resolve()
      .then(() => entry.factory)
      .then(async (factory) => (factory ? factory() : autoMock(await loadActual())));
  }
  const value = await entry.module;
  return value && typeof value === 'object' && 'default' in value ? value : { default: value, ...(value ?? {}) };
}

export function actualSpecifier(specifier, importer = runtime.importer) {
  return `crucible-actual:${encode({ specifier, importer })}`;
}

function encode(value) {
  return Buffer.from(JSON.stringify(value)).toString('base64url');
}

function decode(value) {
  return JSON.parse(Buffer.from(value, 'base64url').toString('utf8'));
}

globalThis.__crucibleMockEntry = entryFor;
globalThis.__crucibleMocked = evaluateEntry;

async function loadActual(specifier, importer) {
  if (typeof globalThis.__crucibleImportActual === 'function') {
    return await globalThis.__crucibleImportActual(specifier, importer);
  }
  return await import(actualSpecifier(specifier, importer));
}

export async function dynamicImport(specifier, importer = runtime.importer) {
  const entry = entryFor(specifier, importer);
  if (entry) return await evaluateEntry(entry, () => loadActual(specifier, importer));
  return await loadActual(specifier, importer);
}

globalThis.__crucibleDynamicImport = dynamicImport;

export async function importActual(specifier) {
  return await loadActual(specifier, runtime.importer);
}

export async function importMock(specifier) {
  const importer = runtime.importer;
  const entry = entryFor(specifier, importer);
  if (!entry) return await loadActual(specifier, importer);
  return await evaluateEntry(entry, () => loadActual(specifier, importer));
}

// ---------------------------------------------------------------------------
// Source transform

function validName(name) {
  return /^[A-Za-z_$][\w$]*$/.test(name);
}

function wrapperId(payload) {
  return `crucible-vmock:${encode(payload)}`;
}

export function decodeVirtual(id) {
  if (id.startsWith('crucible-vmock:')) return { kind: 'vmock', payload: decode(id.slice('crucible-vmock:'.length)) };
  if (id.startsWith('crucible-setup:')) return { kind: 'setup', testUrl: decode(id.slice('crucible-setup:'.length)) };
  if (id.startsWith('crucible-actual:')) return { kind: 'actual', payload: decode(id.slice('crucible-actual:'.length)) };
  return null;
}

export function setupId(testUrl, scope = '') {
  return `crucible-setup:${encode([testUrl, scope])}`;
}

export function wrapperSource(payload) {
  const { specifier, importer, names = [], hasDefault = false } = payload;
  const lines = [];
  lines.push(`const __entry = globalThis.__crucibleMockEntry?.(${JSON.stringify(specifier)}, ${JSON.stringify(importer)});`);
  lines.push(`const __actual = () => import(${JSON.stringify(actualSpecifier(specifier, importer))});`);
  lines.push(`const __mod = __entry ? await globalThis.__crucibleMocked(__entry, __actual) : await __actual();`);
  if (payload.namespace) {
    lines.push('export default __mod;');
  } else {
    lines.push('export default __mod.default;');
    for (const name of names) {
      if (validName(name) && name !== 'default') lines.push(`export const ${name} = __mod[${JSON.stringify(name)}];`);
    }
  }
  return `${lines.join('\n')}\n`;
}

function parseImportClause(clause) {
  let rest = clause.trim();
  let namespace = null;
  let hasDefault = false;
  const names = [];
  const brace = rest.match(/\{([\s\S]*)\}/);
  if (brace) {
    for (const part of brace[1].split(',')) {
      const text = part.trim();
      if (text === '') continue;
      const match = /^(?:type\s+)?([A-Za-z_$][\w$]*)(?:\s+as\s+([A-Za-z_$][\w$]*))?$/.exec(text);
      if (match) names.push(match[1]);
    }
    rest = rest.replace(brace[0], '').replace(/,\s*$/, '').trim();
  }
  const star = /^\*\s+as\s+([A-Za-z_$][\w$]*)$/.exec(rest);
  if (star) {
    namespace = star[1];
    rest = '';
  }
  if (rest !== '') {
    const def = rest.replace(/,$/, '').trim();
    if (validName(def)) hasDefault = true;
  }
  return { namespace, hasDefault, names };
}

function transformImports(code, fileUrl, scope = '', aliases = [], mockedBare = new Set()) {
  let out = '';
  let last = 0;
  const re = /^([ \t]*)import\s+(?:(?:(type)\s+)?([^;]*?)\s+from\s+)?(['"])([^'"\n]+)\4([ \t]*;?)/gm;
  for (const match of code.matchAll(re)) {
    const [whole, indent, typeOnly, clause, , specifier, semi] = match;
    const at = match.index ?? 0;
    if (typeOnly) continue;
    // Leave the runner's own API, virtual specifiers and Node built-ins alone.
    const local =
      specifier.startsWith('.') ||
      specifier.startsWith('/') ||
      specifier.startsWith('file:') ||
      applyAliases(specifier, aliases) !== specifier ||
      mockedBare.has(specifier);
    if (
      specifier === 'vitest' ||
      specifier === 'crucible' ||
      specifier.startsWith('node:') ||
      specifier.startsWith('crucible-') ||
      !local
    ) {
      continue;
    }
    out += code.slice(last, at);
    last = at + whole.length;
    if (!clause || clause.trim() === '') {
      const id = wrapperId({ specifier, importer: fileUrl, scope, names: [], hasDefault: false, sideEffect: true });
      out += `${indent}import ${JSON.stringify(id)}${semi || ''}`;
      continue;
    }
    const parsed = parseImportClause(clause);
    if (parsed.namespace && !parsed.hasDefault && parsed.names.length === 0) {
      const id = wrapperId({ specifier, importer: fileUrl, scope, names: [], hasDefault: false, namespace: true });
      out += `${indent}const ${parsed.namespace} = (await import(${JSON.stringify(id)})).default${semi || ';'}`;
      continue;
    }
    const id = wrapperId({ specifier, importer: fileUrl, scope, names: parsed.names, hasDefault: parsed.hasDefault });
    out += `${indent}import ${clause} from ${JSON.stringify(id)}${semi || ''}`;
  }
  out += code.slice(last);
  return out;
}

function transformExports(code, fileUrl, scope = '', aliases = [], mockedBare = new Set()) {
  let out = '';
  let last = 0;
  const re = /^([ \t]*)export\s+(\{[\s\S]*?\})\s+from\s+(['"])([^'"\n]+)\3([ \t]*;?)/gm;
  for (const match of code.matchAll(re)) {
    const [whole, indent, clause, , specifier, semi] = match;
    const at = match.index ?? 0;
    if (
      specifier === 'vitest' ||
      specifier === 'crucible' ||
      specifier.startsWith('node:') ||
      specifier.startsWith('crucible-') ||
      !(
        specifier.startsWith('.') ||
        specifier.startsWith('/') ||
        specifier.startsWith('file:') ||
        applyAliases(specifier, aliases) !== specifier ||
        mockedBare.has(specifier)
      )
    ) {
      continue;
    }
    const names = [];
    for (const part of clause.slice(1, -1).split(',')) {
      const text = part.trim();
      if (text === '') continue;
      const item = /^(?:type\s+)?([A-Za-z_$][\w$]*)(?:\s+as\s+[A-Za-z_$][\w$]*)?$/.exec(text);
      if (item) names.push(item[1]);
    }
    out += code.slice(last, at);
    last = at + whole.length;
    const id = wrapperId({ specifier, importer: fileUrl, scope, names, hasDefault: false });
    out += `${indent}export ${clause} from ${JSON.stringify(id)}${semi || ''}`;
  }
  out += code.slice(last);
  return out;
}

function statementNames(prefix) {
  const match = /^(?:export\s+)?(?:const|let|var)\s+([\s\S]+?)\s*=\s*$/.exec(prefix.trim());
  if (!match) return [];
  const lhs = match[1].trim();
  if (lhs.startsWith('{') || lhs.startsWith('[')) {
    return [...lhs.matchAll(/([A-Za-z_$][\w$]*)(?=\s*(?::|,|\}|=|$))/g)]
      .map((m) => m[1])
      .filter((name, index, all) => all.indexOf(name) === index);
  }
  return validName(lhs) ? [lhs] : [];
}

function skipString(code, index) {
  const quote = code[index];
  if (quote === '`') {
    let i = index + 1;
    while (i < code.length) {
      if (code[i] === '\\') i += 2;
      else if (code[i] === '`') return i + 1;
      else i++;
    }
    return i;
  }
  let i = index + 1;
  while (i < code.length) {
    if (code[i] === '\\') i += 2;
    else if (code[i] === quote) return i + 1;
    else i++;
  }
  return i;
}

function matchParen(code, open) {
  let depth = 0;
  for (let i = open; i < code.length; ) {
    const c = code[i];
    if (c === '"' || c === "'" || c === '`') {
      i = skipString(code, i);
      continue;
    }
    if (c === '/' && code[i + 1] === '/') {
      i = code.indexOf('\n', i);
      if (i === -1) return code.length;
      continue;
    }
    if (c === '/' && code[i + 1] === '*') {
      const end = code.indexOf('*/', i + 2);
      i = end === -1 ? code.length : end + 2;
      continue;
    }
    if (c === '(') depth++;
    else if (c === ')') {
      depth--;
      if (depth === 0) return i + 1;
    }
    i++;
  }
  return code.length;
}

function extractHoisted(code) {
  const statements = [];
  const exports = [];
  const mocked = new Set();
  const ranges = [];
  let braceDepth = 0;
  for (let i = 0; i < code.length; ) {
    const c = code[i];
    if (c === '"' || c === "'" || c === '`') {
      i = skipString(code, i);
      continue;
    }
    if (c === '/' && code[i + 1] === '/') {
      i = code.indexOf('\n', i);
      if (i === -1) break;
      continue;
    }
    if (c === '/' && code[i + 1] === '*') {
      const end = code.indexOf('*/', i + 2);
      i = end === -1 ? code.length : end + 2;
      continue;
    }
    if (c === '{') {
      braceDepth++;
      i++;
      continue;
    }
    if (c === '}') {
      braceDepth = Math.max(0, braceDepth - 1);
      i++;
      continue;
    }
    if (braceDepth === 0 && code.startsWith('vi', i) && !/[\w$]/.test(code[i - 1] ?? '')) {
      const match = /^vi\s*\.\s*(hoisted|mock|unmock)\s*\(/.exec(code.slice(i));
      if (match) {
        const open = i + match[0].length - 1;
        const close = matchParen(code, open);
        if (match[1] === 'mock') {
          const call = code.slice(i, close);
          const spec = /^vi\s*\.\s*mock\s*\(\s*(['"])([^'"\n]+)\1/.exec(call);
          if (spec) mocked.add(spec[2]);
        }
        const lineStart = code.lastIndexOf('\n', i) + 1;
        let end = close;
        if (code[end] === ';') end++;
        // Include the rest of the line when it is only whitespace or a comment.
        const lineEnd = code.indexOf('\n', end);
        const tail = code.slice(end, lineEnd === -1 ? code.length : lineEnd);
        if (/^[ \t]*(?:\/\/.*)?$/.test(tail)) end = lineEnd === -1 ? code.length : lineEnd;
        const prefix = code.slice(lineStart, i);
        const isDeclaration = /^\s*(?:export\s+)?(?:const|let|var)\s+[\s\S]+=\s*$/.test(prefix);
        const names = isDeclaration ? statementNames(prefix) : [];
        statements.push(code.slice(lineStart, end).trim());
        exports.push(...names);
        ranges.push([lineStart, end]);
        i = end;
        continue;
      }
    }
    i++;
  }
  if (ranges.length === 0) return { code, setup: null, exports: [], mocked };
  let out = '';
  let last = 0;
  for (const [start, end] of ranges) {
    out += code.slice(last, start);
    out += code.slice(start, end).replace(/[^\n]/g, ' ');
    last = end;
  }
  out += code.slice(last);
  return { code: out, setup: statements, exports: [...new Set(exports)], mocked };
}

/**
 * Transform one project module. Returns `{ code, setupSource }`: `code` has
 * mock-aware imports and (for a test file) the setup import; `setupSource` is
 * the virtual setup module when the module hoists mocks.
 */
function transformDefines(code, define) {
  const entries = Object.entries(define ?? {});
  if (entries.length === 0) return code;
  const known = new Map(entries);
  let out = '';
  let at = 0;
  while (at < code.length) {
    const c = code[at];
    if (c === '"' || c === "'" || c === '`') {
      const end = skipString(code, at);
      out += code.slice(at, end);
      at = end;
      continue;
    }
    if (c === '/' && code[at + 1] === '/') {
      let end = code.indexOf('\n', at);
      if (end === -1) end = code.length;
      out += code.slice(at, end);
      at = end;
      continue;
    }
    if (c === '/' && code[at + 1] === '*') {
      const close = code.indexOf('*/', at + 2);
      const end = close === -1 ? code.length : close + 2;
      out += code.slice(at, end);
      at = end;
      continue;
    }
    if (/[A-Za-z_$]/.test(c) && !/[\w$]/.test(code[at - 1] ?? '') && code[at - 1] !== '.') {
      let end = at + 1;
      while (end < code.length && /[\w$]/.test(code[end])) end++;
      const name = code.slice(at, end);
      let next = end;
      while (next < code.length && /[ \t\r\n]/.test(code[next])) next++;
      let previous = at - 1;
      while (previous >= 0 && /[ \t\r\n]/.test(code[previous])) previous--;
      const isKey = code[next] === ':' && (code[previous] === '{' || code[previous] === ',');
      if (known.has(name) && !isKey) out += `(${known.get(name)})`;
      else out += name;
      at = end;
      continue;
    }
    out += c;
    at++;
  }
  return out;
}

function transformDynamicImports(code, fileUrl) {
  let out = '';
  let at = 0;
  while (at < code.length) {
    const c = code[at];
    if (c === '"' || c === "'" || c === '`') {
      const end = skipString(code, at);
      out += code.slice(at, end);
      at = end;
      continue;
    }
    if (c === '/' && code[at + 1] === '/') {
      let end = code.indexOf('\n', at);
      if (end === -1) end = code.length;
      out += code.slice(at, end);
      at = end;
      continue;
    }
    if (c === '/' && code[at + 1] === '*') {
      const close = code.indexOf('*/', at + 2);
      const end = close === -1 ? code.length : close + 2;
      out += code.slice(at, end);
      at = end;
      continue;
    }
    if (c === 'i' && !/[\w$]/.test(code[at - 1] ?? '') && code[at - 1] !== '.') {
      const match = /^import\s*\(\s*(['"])([^'"\n]+)\1\s*\)/.exec(code.slice(at));
      if (match && !match[2].startsWith('crucible-')) {
        const specifier = match[2];
        const call = `globalThis.__crucibleDynamicImport(${JSON.stringify(specifier)}, ${JSON.stringify(fileUrl)})`;
        out += `(globalThis.__crucibleDynamicImport ? ${call} : import(${JSON.stringify(specifier)}))`;
        at += match[0].length;
        continue;
      }
    }
    out += c;
    at++;
  }
  return out;
}

export function transformModule(code, fileUrl, scope = '', aliases = [], defines = {}, carriedMocks = new Set()) {
  const hoisted = extractHoisted(code);
  const mockedBare = new Set([...carriedMocks, ...hoisted.mocked]);
  let source = transformDefines(
    transformDynamicImports(
      transformExports(transformImports(hoisted.code, fileUrl, scope, aliases, mockedBare), fileUrl, scope, aliases, mockedBare),
      fileUrl,
    ),
    defines,
  );
  let setupSource = null;
  let id = null;
  if (hoisted.setup !== null) {
    const lines = [`import { vi } from 'vitest';`, ...hoisted.setup];
    if (hoisted.exports.length > 0) lines.push(`export { ${hoisted.exports.join(', ')} };`);
    setupSource = `${lines.join('\n')}\n`;
    id = setupId(fileUrl, scope);
    const imports = hoisted.exports.length > 0 ? `import { ${hoisted.exports.join(', ')} } from ${JSON.stringify(id)};` : `import ${JSON.stringify(id)};`;
    source = `${imports}\n${source}`;
  }
  return { code: source, setupId: id, setupSource, mockedBare: hoisted.mocked };
}

