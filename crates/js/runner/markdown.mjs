// Compiles a `.crucible.md` document's `js`/`ts` fences into one JavaScript
// module, preserving line numbers (every non-code/frontmatter line blank), as
// the PHP runner compiles its `php` fences. `ts` fences have their types
// stripped by Node, keeping positions, so the same code runs with or without
// the project's Vite.
import * as nodeModule from 'node:module';

function stripTypes(code) {
  if (typeof nodeModule.stripTypeScriptTypes !== 'function') return code;
  const original = process.emitWarning;
  process.emitWarning = (warning, ...rest) => {
    if (String(warning).includes('stripTypeScriptTypes')) return;
    return original.call(process, warning, ...rest);
  };
  try {
    return nodeModule.stripTypeScriptTypes(code, { mode: 'strip' });
  } finally {
    process.emitWarning = original;
  }
}

/** Whether a document holds a `js` or `ts` code fence. */
export function hasScriptFence(markdown) {
  let fence = null;
  for (const raw of markdown.replace(/\r\n/g, '\n').split('\n')) {
    if (fence === null) {
      const open = /^( {0,3})(`{3,}|~{3,})(.*)$/.exec(raw);
      if (!open) continue;
      const char = open[2][0];
      if (char === '`' && open[3].includes('`')) continue;
      const language = (open[3].trim().split(/\s+/)[0] ?? '').toLowerCase();
      if (language === 'js' || language === 'ts') return true;
      fence = { char, length: open[2].length, language };
    } else if (closes(raw, fence)) {
      fence = null;
    }
  }
  return false;
}

function closes(line, fence) {
  const indent = line.length - line.trimStart().length;
  if (indent > 3) return false;
  const rest = line.slice(indent);
  let run = 0;
  while (rest[run] === fence.char) run++;
  return run >= fence.length && rest.slice(run).trim() === '';
}

/** Compiles a Markdown document's js/ts fences, line numbers preserved. */
export function compileMarkdown(markdown) {
  const lines = markdown.replace(/\r\n/g, '\n').split('\n');
  const out = lines.map(() => '');
  let fence = null;
  let sawTypeScript = false;
  for (let index = 0; index < lines.length; index++) {
    const line = lines[index];
    if (fence === null) {
      const open = /^( {0,3})(`{3,}|~{3,})(.*)$/.exec(line);
      if (!open) continue;
      const char = open[2][0];
      if (char === '`' && open[3].includes('`')) continue;
      const language = (open[3].trim().split(/\s+/)[0] ?? '').toLowerCase();
      fence = { char, length: open[2].length, indent: open[1].length, language };
      if (language === 'ts') sawTypeScript = true;
      continue;
    }
    if (closes(line, fence)) {
      fence = null;
      continue;
    }
    if (fence.language === 'js' || fence.language === 'ts') {
      const strip = Math.min(fence.indent, line.match(/^ */)[0].length);
      let code = line.slice(strip);
      if (!fence.started && code.trim() === '') {
        out[index] = '';
        continue;
      }
      fence.started = true;
      out[index] = code;
    }
  }
  const code = out.join('\n');
  return sawTypeScript ? stripTypes(code) : code;
}
