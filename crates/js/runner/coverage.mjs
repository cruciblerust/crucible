// --coverage: V8's precise coverage, taken per test through the inspector of
// this very process (no second process, no NODE_V8_COVERAGE files). With
// callCount, each take returns the counts since the one before, so a take at
// a test's start and one at its end are that test's; what runs outside the
// tests (loading the file, beforeAll, afterAll) is the file's, and crucible
// counts it for each of its tests. Written raw, per test file, as
// `<file with / as __>.v8.json` in the folder CRUCIBLE_JS_COVERAGE names;
// crucible turns it into lines (crates/js/src/coverage.rs).

import { Session } from 'node:inspector/promises';
import { createHash } from 'node:crypto';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

/** @returns {Promise<null | { take: (bucket?: string) => Promise<void>, write: (file: string) => void }>} */
export async function coverage(root) {
  const dir = process.env.CRUCIBLE_JS_COVERAGE;
  if (!dir) return null;
  const prefix = root.endsWith(sep) ? root : root + sep;
  const session = new Session();
  session.connect();
  await session.post('Profiler.enable');
  // For each script's source: a module Vite transformed is read back through its inline map.
  await session.post('Debugger.enable');
  await session.post('Profiler.startPreciseCoverage', { callCount: true, detailed: true });

  const posix = (path) => path.replace(/^\\\\\?\\/, '').replaceAll('\\', '/');
  const prefixPosix = posix(prefix);
  const comparable = (path) => (process.platform === 'win32' ? path.toLowerCase() : path);

  /** The project file a V8 script URL names, root-relative; null outside it. */
  const projectPath = (url) => {
    let path = url;
    if (path.startsWith('file:')) {
      try {
        path = fileURLToPath(path.replace(/\?.*$/, ''));
      } catch {
        return null;
      }
    }
    path = posix(path.replace(/\?.*$/, ''));
    if (
      !comparable(path).startsWith(comparable(prefixPosix)) ||
      comparable(path).includes('/node_modules/')
    ) {
      return null;
    }
    return path.slice(prefixPosix.length);
  };

  let scripts = {};
  let tests = {};
  const sources = new Map();
  const written = new Set();
  mkdirSync(join(dir, 'sources'), { recursive: true });

  return {
    /** Takes what ran since the last take into `bucket`: a test's id, '' for the file's, none to drop it. */
    async take(bucket) {
      const { result } = await session.post('Profiler.takePreciseCoverage');
      if (bucket === undefined) return;
      const into = (tests[bucket] ??= []);
      for (const script of result) {
        const path = projectPath(script.url);
        if (path === null) continue;
        const ranges = [];
        let ran = false;
        for (const fn of script.functions) {
          for (const r of fn.ranges) {
            ranges.push(r.startOffset, r.endOffset, r.count);
            ran ||= r.count > 0;
          }
        }
        if (!ran) continue;
        if (!(script.scriptId in scripts)) {
          if (!sources.has(script.scriptId)) {
            const { scriptSource } = await session.post('Debugger.getScriptSource', { scriptId: script.scriptId });
            // A source is written once a worker, by its hash: a module each file evaluates anew is the same text.
            const hash = createHash('sha256').update(scriptSource).digest('hex');
            if (!written.has(hash)) {
              writeFileSync(join(dir, 'sources', hash), scriptSource);
              written.add(hash);
            }
            sources.set(script.scriptId, hash);
          }
          scripts[script.scriptId] = { path, source: sources.get(script.scriptId) };
        }
        into.push({ script: script.scriptId, ranges });
      }
    },

    /** Writes the file's coverage; the file's own share goes to each of its tests. */
    write(file) {
      const shared = tests[''] ?? [];
      delete tests[''];
      for (const id of Object.keys(tests)) tests[id].push(...shared);
      writeFileSync(join(dir, `${file.replaceAll('/', '__')}.v8.json`), JSON.stringify({ scripts, tests }));
      scripts = {};
      tests = {};
    },
  };
}
