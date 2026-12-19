//! The JavaScript side in the run: `js` in `crucible.md` runs the project's
//! JavaScript test files on warm workers, crucible's own runner or the one
//! named, and folds them into the run: one stream, one report, one exit code
//! with the PHP files. Needs `node` (22.15 or newer) on the PATH.

use std::path::{Path, PathBuf};

mod common;
use common::{crucible, said, says};

const PASSING: &str =
    "import { expect, it } from 'vitest';\nit('adds', () => { expect(1 + 1).toBe(2); });\n";
const FAILING: &str =
    "import { expect, it } from 'vitest';\nit('breaks', () => { expect(1).toBe(2); });\n";

fn project(test: &str, declaration: &str, files: &[(&str, &str)]) -> PathBuf {
    let root = common::root("js", test, &["tests"]);
    std::fs::write(
        root.join("crucible.md"),
        format!("```json\n{{\"js\": {declaration}}}\n```\n"),
    )
    .unwrap();
    std::fs::write(root.join("package.json"), "{\"type\":\"module\"}\n").unwrap();
    for (path, text) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    root
}

/// The event names and test ids the run wrote to its stream.
fn stream(root: &Path) -> Vec<serde_json::Value> {
    std::fs::read_to_string(root.join("events.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

/// Runs `crucible` on `root` with `args`, checks what it said and its exit
/// code, then removes the project.
fn run_says(root: PathBuf, args: &[&str], code: i32, expected: &[&str]) {
    let output = crucible(&root, args);
    let said = said(&output);
    std::fs::remove_dir_all(&root).unwrap();
    says(&said, expected);
    assert_eq!(Some(code), output.status.code(), "{said}");
}

#[test]
fn a_declared_js_side_runs_its_test_files_and_reports_them_with_the_run() {
    let root = project(
        "run",
        "{}",
        &[
            ("tests/a.test.mjs", PASSING),
            ("tests/deep/b.test.ts", FAILING),
            ("tests/helper.mjs", "export const x = 1;\n"),
            ("tests/node_modules/c.test.mjs", FAILING),
        ],
    );
    let events = root.join("events.jsonl");
    let output = crucible(&root, &["--events", events.to_str().unwrap()]);
    let said = said(&output);
    let stream = stream(&root);
    std::fs::remove_dir_all(&root).unwrap();

    says(
        &said,
        &[
            "js crucible's runner",
            "FAIL  tests/deep/b.test.ts::breaks",
            "expected: 1 to be 2",
            "2 tests in 2 files",
            "1 pass, 1 fail",
        ],
    );
    assert!(!said.contains("node_modules"), "{said}");
    assert!(!said.contains("BROKE"), "{said}");
    assert_eq!(Some(1), output.status.code(), "{said}");
    let finished: Vec<_> = stream
        .iter()
        .filter(|e| e["event"] == "test:finish")
        .map(|e| e["id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        {
            let mut f = finished.clone();
            f.sort();
            f
        },
        ["tests/a.test.mjs::adds", "tests/deep/b.test.ts::breaks"]
    );
    assert_eq!(stream.first().unwrap()["event"], "run:start");
    assert_eq!(stream.first().unwrap()["files"], 2);
    assert_eq!(stream.last().unwrap()["event"], "run:finish");
}

#[test]
fn a_passing_js_side_exits_0_and_keeps_v8s_compile_cache() {
    let root = project("pass", "{}", &[("tests/a.test.mjs", PASSING)]);
    let output = crucible(&root, &[]);
    let cache = root.join(".crucible.cache/node-compile");
    let cached = cache.is_dir() && std::fs::read_dir(&cache).unwrap().next().is_some();
    std::fs::remove_dir_all(&root).unwrap();

    assert_eq!(Some(0), output.status.code(), "{}", said(&output));
    assert!(
        cached,
        "V8's compile cache was not written under the run's cache"
    );
}

#[test]
fn php_and_js_files_share_one_run() {
    let root = project(
        "mixed",
        "{}",
        &[
            ("tests/a.test.mjs", PASSING),
            (
                "tests/A.crucible.md",
                "# A\n\n```php\nit('holds', function (): void { expect(1)->toBe(1); });\n```\n",
            ),
        ],
    );
    run_says(root, &[], 0, &["2 tests in 2 files", "2 pass"]);
}

#[test]
fn php_and_vue_sfc_tests_run_together_with_coverage() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../js/tests/fixture-vue");
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let config_path = dir.path().join("crucible.md");
    let config = serde_json::json!({
        "js": {},
        "source": ["src"],
        "cacheDirectory": cache.to_string_lossy(),
    });
    std::fs::write(&config_path, format!("```json\n{config}\n```\n")).unwrap();
    let output = crucible(
        &root,
        &[
            "--config",
            config_path.to_str().unwrap(),
            "--filter",
            "/renders its props|meets the php side/",
            "--coverage",
            "--format",
            "agent",
        ],
    );
    let text = said(&output);
    assert_eq!(Some(0), output.status.code(), "{text}");
    says(&text, &["2 tests in 2 files", "2 pass"]);
    let coverage = std::fs::read_to_string(cache.join("coverage-lines.json")).unwrap();
    let value: serde_json::Value = serde_json::from_str(&coverage).unwrap();
    let tests = value["tests"].as_object().expect("coverage tests");
    assert!(
        tests
            .keys()
            .any(|id| id.starts_with("tests/Counter.test.ts::")),
        "no Vue test in {coverage}"
    );
    assert!(
        tests
            .keys()
            .any(|id| id.starts_with("tests/Mixed.crucible.md::")),
        "no PHP test in {coverage}"
    );
}

#[test]
fn php_and_js_files_run_at_the_same_time() {
    let root = project(
        "together",
        "{}",
        &[
            (
                "tests/meet.test.mjs",
                r#"import { expect, it } from 'vitest';
import { existsSync, writeFileSync } from 'node:fs';
it('meets the php side', async () => {
  writeFileSync('js-here', '1');
  const until = Date.now() + 5000;
  while (!existsSync('php-here') && Date.now() < until) await new Promise((r) => setTimeout(r, 10));
  expect(existsSync('php-here')).toBe(true);
});
"#,
            ),
            (
                "tests/Meet.crucible.md",
                r#"# Meet

```php
it('meets the js side', function (): void {
    file_put_contents('php-here', '1');
    $until = microtime(true) + 5;
    while (!file_exists('js-here') && microtime(true) < $until) {
        usleep(10000);
    }
    expect(file_exists('js-here'))->toBe(true);
});
```
"#,
            ),
        ],
    );
    run_says(root, &["--jobs", "2"], 0, &["2 tests in 2 files", "2 pass"]);
}

#[test]
fn the_filter_reaches_the_workers() {
    let root = project(
        "filter",
        "{}",
        &[("tests/a.test.mjs", PASSING), ("tests/b.test.mjs", FAILING)],
    );
    run_says(
        root,
        &["--filter", "adds"],
        0,
        &[
            "1 tests in 2 files",
            "1 pass",
            "1 tests left out by the filter",
        ],
    );
}

#[test]
fn a_file_that_does_not_load_breaks_the_run() {
    let root = project(
        "broken",
        "{}",
        &[
            ("tests/a.test.mjs", PASSING),
            ("tests/b.test.mjs", "import './missing.mjs';\n"),
        ],
    );
    run_says(
        root,
        &[],
        1,
        &[
            "BROKE tests/b.test.mjs (exit 2)",
            "did not load",
            "1 files did not load",
        ],
    );
}

/// A runner of the project's own that speaks the protocol: each file it is
/// given is one passing test named after it.
const EXTERNAL: &str = r#"import { readFileSync, writeSync } from 'node:fs';
import { createInterface } from 'node:readline';
const [flag, rulesFile, root, filter] = process.argv.slice(2);
if (flag !== '--crucible-worker') process.exit(9);
const rules = JSON.parse(readFileSync(rulesFile, 'utf8'));
let seq = 0;
const emit = (event, payload) => writeSync(1, JSON.stringify({ ver: rules.events.version, event, ts: new Date().toISOString(), seq: ++seq, ...payload }) + '\n');
for await (const file of createInterface({ input: process.stdin })) {
  const id = `${file}::external`;
  emit('suite:start', { file });
  emit('test:start', { id });
  emit('test:finish', { id, outcome: 'pass', duration: 0, assertions: 1 });
  emit('suite:finish', { file, counts: { pass: 1 }, left_out: 0 });
  writeSync(1, JSON.stringify({ worker: 'done', file, code: 0, stderr: `root ${root === process.cwd()} filter ${filter}` }) + '\n');
}
"#;

#[test]
fn a_named_runner_that_speaks_the_protocol_runs_in_crucibles_place() {
    let root = project(
        "external",
        "{\"runner\": \"tools/runner.mjs\"}",
        &[
            ("tools/runner.mjs", EXTERNAL),
            ("tests/a.test.mjs", FAILING),
            ("tests/b.test.mjs", FAILING),
        ],
    );
    let output = crucible(&root, &["--jobs", "1"]);
    std::fs::remove_dir_all(&root).unwrap();
    let said = said(&output);
    says(
        &said,
        &[
            "js tools/runner.mjs",
            "2 tests in 2 files",
            "2 pass",
            "node said, running tests/a.test.mjs:",
            "root true filter ",
        ],
    );
    assert_eq!(Some(0), output.status.code(), "{said}");
}

#[test]
fn js_and_vitest_together_are_refused() {
    let root = common::root("js", "both", &["tests"]);
    std::fs::write(
        root.join("crucible.md"),
        "```json\n{\"js\": {}, \"vitest\": {}}\n```\n",
    )
    .unwrap();
    let output = crucible(&root, &[]);
    std::fs::remove_dir_all(&root).unwrap();
    says(&said(&output), &["declares both `js` and `vitest`"]);
    assert_eq!(Some(2), output.status.code());
}

#[test]
fn a_js_declaration_it_cannot_read_is_refused() {
    let root = project(
        "refused",
        "{\"binary\": \"x\"}",
        &[("tests/a.test.mjs", PASSING)],
    );
    let output = crucible(&root, &[]);
    std::fs::remove_dir_all(&root).unwrap();
    says(&said(&output), &["crucible.md declares `js` as {}"]);
    assert_eq!(Some(2), output.status.code());
}

#[test]
fn related_runs_the_test_files_whose_imports_reach_the_change() {
    let root = project(
        "related",
        "{}",
        &[
            (
                "src/price.ts",
                "export const price = (n: number) => n * 2;\n",
            ),
            (
                "src/cart.ts",
                "import { price } from './price.js';\nexport const total = (ns: number[]) => ns.map(price).reduce((a, b) => a + b, 0);\n",
            ),
            ("src/other.ts", "export const other = 1;\n"),
            (
                "tests/cart.test.ts",
                "import { expect, it } from 'vitest';\nimport { total } from '../src/cart.js';\nit('totals', () => { expect(total([1, 2])).toBe(6); });\n",
            ),
            (
                "tests/other.test.ts",
                "import { expect, it } from 'vitest';\nimport { other } from '../src/other.js';\nit('is one', () => { expect(other).toBe(1); });\n",
            ),
        ],
    );
    run_says(
        root,
        &["--related", "src/price.ts"],
        0,
        &[
            "the JavaScript side runs the 1 of 2 test files that reach 1 changed modules",
            "1 tests in 1 files",
            "1 pass",
        ],
    );
}

#[test]
fn related_selection_is_the_same_with_a_named_runner() {
    let root = project(
        "related-external",
        "{\"runner\": \"tools/runner.mjs\"}",
        &[
            ("tools/runner.mjs", EXTERNAL),
            (
                "src/price.ts",
                "export const price = (n: number) => n * 2;\n",
            ),
            (
                "tests/cart.test.ts",
                "import { price } from '../src/price.js';\n",
            ),
            ("tests/other.test.ts", "export const other = 1;\n"),
        ],
    );
    run_says(
        root,
        &["--related", "src/price.ts"],
        0,
        &[
            "the JavaScript side runs the 1 of 2 test files that reach 1 changed modules",
            "1 tests in 1 files",
            "1 pass",
        ],
    );
}

#[test]
fn coverage_counts_the_lines_each_test_ran_through_v8_with_no_php_driver() {
    let root = project(
        "coverage",
        "{}",
        &[
            (
                "src/price.ts",
                "export function price(n: number): number {\n  if (n < 0) {\n    throw new Error('negative');\n  }\n  return n * 2;\n}\n\nexport const unit = price(1);\n",
            ),
            (
                "tests/price.test.ts",
                "import { expect, it } from 'vitest';\nimport { price } from '../src/price.js';\nit('doubles', () => { expect(price(2)).toBe(4); });\n",
            ),
        ],
    );
    std::fs::write(
        root.join("crucible.md"),
        "```json\n{\"js\": {}, \"source\": [\"src\"]}\n```\n",
    )
    .unwrap();
    let output = crucible(&root, &["--coverage"]);
    let lines = std::fs::read_to_string(root.join(".crucible.cache/coverage-lines.json"));
    std::fs::remove_dir_all(&root).unwrap();
    says(
        &said(&output),
        &["1 tests in 1 files", "75.00%  src/price.ts  3", "3/4 lines"],
    );
    let lines: serde_json::Value = serde_json::from_str(&lines.unwrap()).unwrap();
    assert_eq!(
        lines["tests"]["tests/price.test.ts::doubles"]["src/price.ts"],
        serde_json::json!([2, 5, 8])
    );
    assert_eq!(
        lines["executable"]["src/price.ts"],
        serde_json::json!([2, 3, 5, 8])
    );
    assert!(
        lines["hashes"]["src/price.ts"]
            .as_str()
            .is_some_and(|h| h.len() == 64)
    );
}

#[test]
fn a_script_named_as_a_path_is_never_a_php_test_file() {
    let root = project(
        "helper-path",
        "{}",
        &[
            ("tests/helper.ts", "export const one = 1;\n"),
            (
                "tests/one.test.ts",
                "import { expect, it } from 'vitest';\nimport { one } from './helper.js';\nit('is one', () => { expect(one).toBe(1); });\n",
            ),
        ],
    );
    run_says(
        root,
        &["tests/helper.ts", "tests/one.test.ts"],
        0,
        &["1 tests in 1 files", "1 pass"],
    );
}

#[test]
fn only_selects_the_php_or_javascript_side() {
    let root = project(
        "only",
        "{}",
        &[
            ("tests/a.test.mjs", PASSING),
            (
                "tests/P.crucible.md",
                "# P\n\n```php\nit('passes', function (): void { expect(1)->toBe(1); });\n```\n",
            ),
        ],
    );
    let php_events = root.join("php.jsonl");
    let output = crucible(
        &root,
        &["--only", "php", "--events", php_events.to_str().unwrap()],
    );
    let php_said = said(&output);
    assert_eq!(Some(0), output.status.code(), "{php_said}");
    assert!(php_said.contains("1 tests in 1 files"), "{php_said}");
    assert!(!php_said.contains("a.test.mjs"), "{php_said}");
    let stream = std::fs::read_to_string(&php_events).unwrap();
    assert!(
        stream.contains("tests/P.crucible.md::it passes"),
        "{stream}"
    );
    assert!(!stream.contains("a.test.mjs"), "{stream}");

    let js_events = root.join("js.jsonl");
    let output = crucible(
        &root,
        &["--only", "js", "--events", js_events.to_str().unwrap()],
    );
    let js_said = said(&output);
    let js_stream = std::fs::read_to_string(&js_events).unwrap();
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(Some(0), output.status.code(), "{js_said}");
    assert!(js_said.contains("1 tests in 1 files"), "{js_said}");
    assert!(!js_said.contains("P.crucible.md"), "{js_said}");
    assert!(js_stream.contains("tests/a.test.mjs::adds"), "{js_stream}");
    assert!(!js_stream.contains("P.crucible.md"), "{js_stream}");
}

#[test]
fn js_tests_read_frontmatter_context() {
    let root = project(
        "meta",
        "{}",
        &[
            (
                "tests/crucible.md",
                "---\nvars:\n  source: src\n  threshold: 3\nrefs:\n  ticket: PROJ-7\ntags: [js, meta]\n---\n\n# Scope\n",
            ),
            (
                "tests/meta.test.mjs",
                r#"import { expect, it, meta } from 'crucible';

it('reads context by parameter and meta()', ({ source, threshold }) => {
  expect(source).toBe('src');
  expect(threshold).toBe(3);
  expect(meta('source')).toBe('src');
  expect(meta('refs.ticket')).toBe('PROJ-7');
  expect(meta('tags')).toEqual(['js', 'meta']);
});
"#,
            ),
        ],
    );
    let output = crucible(&root, &[]);
    let said = said(&output);
    std::fs::remove_dir_all(&root).unwrap();
    says(&said, &["1 tests in 1 files", "1 pass"]);
    assert_eq!(Some(0), output.status.code(), "{said}");
}

#[test]
fn a_markdown_document_runs_js_and_ts_fences_beside_php() {
    let root = project(
        "md-cells",
        "{}",
        &[(
            "tests/Mixed.crucible.md",
            r#"---
vars:
  factor: 3
---
# Mixed

```php
it('php side', function (): void {
    expect(2 + 2)->toBe(4);
});
```

```js
import { expect, it } from 'vitest';
it('js side', ({ factor }) => {
    expect(1 + 1).toBe(2);
    expect(factor).toBe(3);
});
```

```ts
const double = (n: number): number => n * 2;
it('ts side', () => {
    expect(double(4)).toBe(8);
});
```
"#,
        )],
    );
    let events = root.join("events.jsonl");
    let output = crucible(&root, &["--events", events.to_str().unwrap()]);
    let said = said(&output);
    let stream = std::fs::read_to_string(&events).unwrap();
    std::fs::remove_dir_all(&root).unwrap();
    says(&said, &["3 pass"]);
    assert_eq!(Some(0), output.status.code(), "{said}");
    assert!(
        stream.contains("tests/Mixed.crucible.md::it php side"),
        "{stream}"
    );
    assert!(
        stream.contains("tests/Mixed.crucible.md::js side"),
        "{stream}"
    );
    assert!(
        stream.contains("tests/Mixed.crucible.md::ts side"),
        "{stream}"
    );
}
