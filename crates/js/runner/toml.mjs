// A small TOML reader for the project's `crucible.toml`: tables, dotted and
// quoted keys, inline tables, arrays, basic and literal strings and the scalar
// values the JS side reads. Comments and whitespace are skipped; a malformed
// value names the line. The Rust side remains the validator for the whole
// project file; this reader lets a JS worker read `[js]` directly.
export function parseToml(source) {
  const root = {};
  let current = root;
  const lines = source.replace(/\r\n/g, '\n').replace(/\r/g, '\n').split('\n');

  const fail = (line, message) => {
    throw new Error(`crucible.toml line ${line + 1}: ${message}`);
  };

  for (let lineIndex = 0; lineIndex < lines.length; lineIndex++) {
    const raw = stripComment(lines[lineIndex]).trim();
    if (raw === '') continue;

    if (raw.startsWith('[[')) {
      if (!raw.endsWith(']]')) fail(lineIndex, 'an array table header must end with ]]');
      const path = parseKeyPath(raw.slice(2, -2), lineIndex, fail);
      const parent = ensurePath(root, path.slice(0, -1), lineIndex, fail);
      const last = path[path.length - 1];
      if (path.length === 0) fail(lineIndex, 'an empty table name');
      if (!Array.isArray(parent[last])) parent[last] = [];
      if (!Array.isArray(parent[last])) fail(lineIndex, `\`${path.join('.')}\` is not an array table`);
      const entry = {};
      parent[last].push(entry);
      current = entry;
      continue;
    }

    if (raw.startsWith('[')) {
      if (!raw.endsWith(']')) fail(lineIndex, 'a table header must end with ]');
      const path = parseKeyPath(raw.slice(1, -1), lineIndex, fail);
      if (path.length === 0) fail(lineIndex, 'an empty table name');
      current = ensurePath(root, path, lineIndex, fail);
      continue;
    }

    const equals = topLevelEquals(raw);
    if (equals === -1) fail(lineIndex, 'expected `key = value`');
    const key = parseKeyPath(raw.slice(0, equals).trim(), lineIndex, fail);
    if (key.length === 0) fail(lineIndex, 'an empty key');
    let valueText = raw.slice(equals + 1).trim();
    let consumed = lineIndex;
    while (!balanced(valueText)) {
      consumed++;
      if (consumed >= lines.length) fail(lineIndex, 'a value never closes');
      valueText += `\n${stripComment(lines[consumed]).trim()}`;
    }
    const parser = new ValueParser(valueText, (message) => fail(consumed, message));
    const value = parser.parse();
    parser.skipWhitespace();
    if (!parser.atEnd()) parser.fail('unexpected text after the value');
    const target = ensurePath(current, key.slice(0, -1), lineIndex, fail);
    const last = key[key.length - 1];
    if (Object.prototype.hasOwnProperty.call(target, last)) fail(lineIndex, `duplicate key \`${key.join('.')}\``);
    target[last] = value;
    lineIndex = consumed;
  }
  return root;
}

function stripComment(line) {
  let quote = null;
  for (let i = 0; i < line.length; i++) {
    const ch = line[i];
    if (quote !== null) {
      if (quote === '"' && ch === '\\') i++;
      else if (ch === quote) quote = null;
      continue;
    }
    if (ch === '"' || ch === "'") quote = ch;
    else if (ch === '#') return line.slice(0, i);
  }
  return line;
}

function topLevelEquals(line) {
  let quote = null;
  let depth = 0;
  for (let i = 0; i < line.length; i++) {
    const ch = line[i];
    if (quote !== null) {
      if (quote === '"' && ch === '\\') i++;
      else if (ch === quote) quote = null;
      continue;
    }
    if (ch === '"' || ch === "'") quote = ch;
    else if (ch === '[' || ch === '{') depth++;
    else if (ch === ']' || ch === '}') depth--;
    else if (ch === '=' && depth === 0) return i;
  }
  return -1;
}

function balanced(text) {
  let quote = null;
  let depth = 0;
  for (let i = 0; i < text.length; i++) {
    const ch = text[i];
    if (quote !== null) {
      if (quote === '"' && ch === '\\') i++;
      else if (ch === quote) quote = null;
      continue;
    }
    if (ch === '"' || ch === "'") quote = ch;
    else if (ch === '[' || ch === '{') depth++;
    else if (ch === ']' || ch === '}') depth--;
  }
  return quote === null && depth === 0;
}

function parseKeyPath(text, lineIndex, fail) {
  const parts = [];
  let at = 0;
  const skip = () => {
    while (at < text.length && /[ \t]/.test(text[at])) at++;
  };
  skip();
  if (at >= text.length) return [];
  for (;;) {
    skip();
    if (at >= text.length) fail(lineIndex, `bad key \`${text}\``);
    const quote = text[at];
    if (quote === '"' || quote === "'") {
      at++;
      let raw = '';
      let closed = false;
      while (at < text.length) {
        const ch = text[at++];
        if (quote === '"' && ch === '\\') {
          if (at >= text.length) fail(lineIndex, `bad quoted key \`${text}\``);
          raw += ch + text[at++];
        } else if (ch === quote) {
          closed = true;
          break;
        } else {
          raw += ch;
        }
      }
      if (!closed) fail(lineIndex, `unclosed key \`${text}\``);
      try {
        parts.push(quote === '"' ? JSON.parse(`"${raw}"`) : raw);
      } catch {
        fail(lineIndex, `bad quoted key \`${raw}\``);
      }
    } else {
      const start = at;
      while (at < text.length && text[at] !== '.' && !/[ \t]/.test(text[at])) at++;
      const bare = text.slice(start, at);
      if (bare === '') fail(lineIndex, `bad key \`${text}\``);
      parts.push(bare);
    }
    skip();
    if (at >= text.length) return parts;
    if (text[at] !== '.') fail(lineIndex, `bad key \`${text}\``);
    at++;
  }
}

function ensurePath(root, path, lineIndex, fail) {
  let current = root;
  for (const part of path) {
    if (current[part] === undefined) current[part] = {};
    if (current[part] === null || typeof current[part] !== 'object' || Array.isArray(current[part])) {
      fail(lineIndex, `\`${path.join('.')}\` is not a table`);
    }
    current = current[part];
  }
  return current;
}

class ValueParser {
  constructor(text, fail) {
    this.text = text;
    this.at = 0;
    this.fail = fail;
  }

  fail(message) {
    throw new Error(message);
  }

  atEnd() {
    return this.at >= this.text.length;
  }

  skipWhitespace() {
    while (this.at < this.text.length && /[\s]/.test(this.text[this.at])) this.at++;
  }

  parse() {
    this.skipWhitespace();
    if (this.at >= this.text.length) this.fail('missing value');
    const ch = this.text[this.at];
    if (ch === '"' || ch === "'") return this.parseString();
    if (ch === '[') return this.parseArray();
    if (ch === '{') return this.parseInlineTable();
    const start = this.at;
    while (this.at < this.text.length && !/[\s,\]}]/.test(this.text[this.at])) this.at++;
    const token = this.text.slice(start, this.at);
    if (token === 'true') return true;
    if (token === 'false') return false;
    if (token === 'inf' || token === '+inf') return Infinity;
    if (token === '-inf') return -Infinity;
    if (token === 'nan' || token === '+nan' || token === '-nan') return NaN;
    const number = token.replaceAll('_', '');
    if (/^[+-]?(?:0|[1-9]\d*)(?:\.\d+)?(?:[eE][+-]?\d+)?$/.test(number)) return Number(number);
    if (/^0x[0-9a-fA-F_]+$/.test(token)) return Number(token.replaceAll('_', ''));
    if (/^0o[0-7_]+$/.test(token)) return Number(`0o${token.slice(2).replaceAll('_', '')}`);
    if (/^0b[01_]+$/.test(token)) return Number(`0b${token.slice(2).replaceAll('_', '')}`);
    return token;
  }

  parseString() {
    const quote = this.text[this.at];
    if (this.text.startsWith(quote.repeat(3), this.at)) {
      this.at += 3;
      const end = this.text.indexOf(quote.repeat(3), this.at);
      if (end === -1) this.fail('an unclosed multiline string');
      let value = this.text.slice(this.at, end);
      if (value.startsWith('\n')) value = value.slice(1);
      this.at = end + 3;
      return quote === '"' ? this.unescape(value) : value;
    }
    this.at++;
    let value = '';
    let closed = false;
    while (this.at < this.text.length) {
      const ch = this.text[this.at++];
      if (ch === quote) {
        closed = true;
        break;
      }
      if (quote === '"' && ch === '\\') {
        if (this.at >= this.text.length) this.fail('a trailing backslash');
        value += ch + this.text[this.at++];
      } else {
        value += ch;
      }
    }
    if (!closed) this.fail('an unclosed string');
    return quote === '"' ? this.unescape(value) : value;
  }

  unescape(value) {
    return value.replace(/\\(["\\bfnrt]|u[0-9a-fA-F]{4})/g, (match, escape) => {
      switch (escape[0]) {
        case '"': return '"';
        case '\\': return '\\';
        case 'b': return '\b';
        case 'f': return '\f';
        case 'n': return '\n';
        case 'r': return '\r';
        case 't': return '\t';
        case 'u': return String.fromCharCode(parseInt(escape.slice(1), 16));
        default: return match;
      }
    });
  }

  parseArray() {
    this.at++;
    const out = [];
    for (;;) {
      this.skipWhitespace();
      if (this.text[this.at] === ']') {
        this.at++;
        return out;
      }
      out.push(this.parse());
      this.skipWhitespace();
      if (this.text[this.at] === ',') {
        this.at++;
        continue;
      }
      if (this.text[this.at] === ']') {
        this.at++;
        return out;
      }
      this.fail('expected `,` or `]` in an array');
    }
  }

  parseInlineTable() {
    this.at++;
    const out = {};
    for (;;) {
      this.skipWhitespace();
      if (this.text[this.at] === '}') {
        this.at++;
        return out;
      }
      const start = this.at;
      let quote = null;
      while (this.at < this.text.length) {
        const ch = this.text[this.at];
        if (quote !== null) {
          if (quote === '"' && ch === '\\') this.at++;
          else if (ch === quote) quote = null;
        } else if (ch === '"' || ch === "'") {
          quote = ch;
        } else if (ch === '=') {
          break;
        }
        this.at++;
      }
      if (this.text[this.at] !== '=') this.fail('expected `key = value` in an inline table');
      const key = parseKeyPath(this.text.slice(start, this.at).trim(), -1, (_, message) => this.fail(message));
      this.at++;
      this.skipWhitespace();
      const value = this.parse();
      let target = out;
      for (const part of key.slice(0, -1)) {
        target[part] ??= {};
        target = target[part];
      }
      target[key[key.length - 1]] = value;
      this.skipWhitespace();
      if (this.text[this.at] === ',') {
        this.at++;
        continue;
      }
      if (this.text[this.at] === '}') {
        this.at++;
        return out;
      }
      this.fail('expected `,` or `}` in an inline table');
    }
  }
}
