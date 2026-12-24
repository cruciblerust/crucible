//! The runner run by the project's `node` on the fixture projects: every
//! test's id and outcome, and the stream around them, as `crucible_events`
//! reads it. `fixture-node` has no Vite: Node loads its files. `fixture-vue`
//! has its own Vite, `@vitejs/plugin-vue` and Vue: install them first with
//! `npm ci --prefix crates/js/tests/fixture-vue` (a missing install fails,
//! never skips).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Output;

use crucible_events::Frame;
use crucible_js::Runner;
use crucible_js::pool::{self, Said};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join(name)
}

fn scratch(test: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!("crucible-js-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    base
}

fn run(test: &str, root: &Path, file: &str, filter: Option<&str>) -> Output {
    let runner = Runner::install(&scratch(test)).unwrap();
    runner
        .command("node", root, file, filter)
        .output()
        .expect("node runs: the runner needs it on PATH")
}

/// Runs `file` through `runner`, optionally updating snapshots.
fn run_file(runner: &Runner, root: &Path, file: &str, update: bool) -> Output {
    let mut command = runner.command("node", root, file, None);
    if update {
        command.env("CRUCIBLE_JS_UPDATE_SNAPSHOTS", "1");
    }
    command.output().unwrap()
}

fn assert_outcomes(output: &Output, expected: &[&str]) {
    let got = outcomes(&frames(output));
    let got: Vec<&str> = got.values().map(String::as_str).collect();
    assert_eq!(got, expected, "{}", String::from_utf8_lossy(&output.stdout));
}

/// Every line of stdout as an event: a line that is not one fails the test.
fn frames(output: &Output) -> Vec<Frame> {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| Frame::parse(line).unwrap_or_else(|e| panic!("not an event: {e}")))
        .collect()
}

/// Each finished test's outcome by its id.
fn outcomes(frames: &[Frame]) -> BTreeMap<String, String> {
    frames
        .iter()
        .filter(|f| f.event == "test:finish")
        .map(|f| {
            (
                f.payload["id"].as_str().unwrap().to_owned(),
                f.payload["outcome"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[test]
fn every_outcome_of_the_rules_comes_from_a_node_test_file() {
    let output = run(
        "outcomes",
        &fixture("fixture-node"),
        "tests/outcomes.test.mjs",
        None,
    );
    let frames = frames(&output);
    let got = outcomes(&frames);
    let id = |name: &str| format!("tests/outcomes.test.mjs::{name}");
    let expected: BTreeMap<String, String> = [
        ("outcomes > passes", "pass"),
        ("outcomes > fails", "fail"),
        ("outcomes > errors", "error"),
        ("outcomes > is skipped", "skip"),
        ("outcomes > is to do", "incomplete"),
        ("outcomes > asserts nothing", "risky"),
        ("outcomes > awaits", "pass"),
        ("outcomes > times out", "error"),
        ("outcomes > leaves a rejection behind", "error"),
        ("outcomes > prints", "pass"),
        ("hooks > inner > one", "pass"),
        ("each > 1 + 1 = 2", "pass"),
        ("each > 2 + 3 = 5", "pass"),
    ]
    .into_iter()
    .map(|(name, outcome)| (id(name), outcome.to_owned()))
    .collect();
    assert_eq!(got, expected);
    // A defect among them, and still 0, as the PHP runner: the outcomes carry the verdict.
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    // The stream: suite:start first, suite:finish last with the counts, seq 1, 2, ...
    assert_eq!(frames.first().unwrap().event, "suite:start");
    let last = frames.last().unwrap();
    assert_eq!(last.event, "suite:finish");
    assert_eq!(last.payload["counts"]["pass"], 6);
    assert_eq!(last.payload["left_out"], 0);
    for (i, frame) in frames.iter().enumerate() {
        assert_eq!(frame.seq, i as u64 + 1);
    }

    // What a test printed is its own event; stdout carried nothing else.
    let printed: Vec<_> = frames.iter().filter(|f| f.event == "test:output").collect();
    assert_eq!(printed.len(), 1);
    assert_eq!(printed[0].payload["output"], "hello from a test\n");

    // A failed expectation says what was expected.
    let failed = frames
        .iter()
        .find(|f| f.event == "test:finish" && f.payload["outcome"] == "fail")
        .unwrap();
    assert!(
        failed.payload["message"]
            .as_str()
            .unwrap()
            .contains("to equal { a: 2 }")
    );
}

#[test]
fn module_mocking_works_with_hoisting_and_dynamic_imports() {
    let output = run(
        "mocks",
        &fixture("fixture-node"),
        "tests/mocks.test.mjs",
        None,
    );
    let got = outcomes(&frames(&output));
    assert!(
        got.values().all(|outcome| outcome == "pass"),
        "outcomes: {got:?}\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(got.len(), 2);
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn module_mocking_auto_mocks_without_a_factory() {
    let output = run(
        "automock",
        &fixture("fixture-node"),
        "tests/auto-mock.test.mjs",
        None,
    );
    let got = outcomes(&frames(&output));
    assert_eq!(got.values().collect::<Vec<_>>(), ["pass"]);
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn the_vi_api_and_custom_matchers_work() {
    let output = run(
        "compat",
        &fixture("fixture-node"),
        "tests/compat.test.mjs",
        None,
    );
    let frames = frames(&output);
    let got = outcomes(&frames);
    assert!(
        got.values().all(|outcome| outcome == "pass"),
        "outcomes: {got:?}\n{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn a_file_snapshot_is_written_once_then_matched() {
    let base = scratch("snapshot");
    let root = base.join("project");
    std::fs::create_dir_all(root.join("tests")).unwrap();
    std::fs::write(
        root.join("tests/snap.test.mjs"),
        "import { expect, it } from 'vitest';\nit('stores', () => { expect({ a: 1 }).toMatchSnapshot(); });\n",
    )
    .unwrap();
    let runner = Runner::install(&base.join("runner")).unwrap();
    let first = run_file(&runner, &root, "tests/snap.test.mjs", false);
    assert_outcomes(&first, &["pass"]);
    let snapshot = root.join("tests/__snapshots__/snap.test.mjs.snap");
    let text = std::fs::read_to_string(&snapshot).unwrap();
    assert!(text.starts_with("// Vitest Snapshot v1"), "{text}");
    assert!(text.contains("exports[`stores 1`]"), "{text}");
    assert!(text.contains("\"a\": 1"), "{text}");
    let second = run_file(&runner, &root, "tests/snap.test.mjs", false);
    assert_outcomes(&second, &["pass"]);
    std::fs::write(
        &snapshot,
        "// Crucible Snapshot v1\n\nexports[\"stores 1\"] = \"{ b: 2 }\";\n",
    )
    .unwrap();
    let third = run_file(&runner, &root, "tests/snap.test.mjs", false);
    assert_outcomes(&third, &["fail"]);
    let fourth = run_file(&runner, &root, "tests/snap.test.mjs", true);
    assert_outcomes(&fourth, &["pass"]);
    let updated = std::fs::read_to_string(&snapshot).unwrap();
    assert!(updated.contains("\"a\": 1"), "{updated}");
    let fifth = run_file(&runner, &root, "tests/snap.test.mjs", false);
    assert_outcomes(&fifth, &["pass"]);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_foreign_snapshot_file_is_refused_until_update_snapshots() {
    let base = scratch("foreign-snapshot");
    let root = base.join("project");
    std::fs::create_dir_all(root.join("tests/__snapshots__")).unwrap();
    std::fs::write(root.join("package.json"), "{\"type\":\"module\"}\n").unwrap();
    std::fs::write(
        root.join("tests/snap.test.mjs"),
        "import { expect, it } from 'vitest';\nit('stores', () => { expect({ a: 1 }).toMatchSnapshot(); });\n",
    )
    .unwrap();
    let snapshot = root.join("tests/__snapshots__/snap.test.mjs.snap");
    std::fs::write(
        &snapshot,
        "// Some Other Snapshot v1\n\nexports[`stores 1`] = `\n{ a: 1 }\n`;\n",
    )
    .unwrap();
    let runner = Runner::install(&scratch("foreign-snapshot-runner")).unwrap();
    let refused = run_file(&runner, &root, "tests/snap.test.mjs", false);
    let failed = frames(&refused);
    let message = failed
        .iter()
        .find(|f| f.event == "test:finish")
        .and_then(|f| f.payload["message"].as_str())
        .unwrap_or_default();
    assert!(
        message.contains("not a snapshot format Crucible reads"),
        "{message}"
    );
    assert_outcomes(&refused, &["fail"]);
    let updated = run_file(&runner, &root, "tests/snap.test.mjs", true);
    assert_outcomes(&updated, &["pass"]);
    let text = std::fs::read_to_string(&snapshot).unwrap();
    assert!(text.starts_with("// Vitest Snapshot v1"), "{text}");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn typescript_runs_with_no_vite_its_types_stripped_by_node() {
    let output = run(
        "typed",
        &fixture("fixture-node"),
        "tests/typed.test.ts",
        None,
    );
    assert_eq!(
        outcomes(&frames(&output)).into_values().collect::<Vec<_>>(),
        ["pass"]
    );
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn a_filter_leaves_out_what_it_does_not_name_and_counts_it() {
    let output = run(
        "filter",
        &fixture("fixture-node"),
        "tests/outcomes.test.mjs",
        Some("*hooks*"),
    );
    let frames = frames(&output);
    assert_eq!(
        outcomes(&frames).into_keys().collect::<Vec<_>>(),
        ["tests/outcomes.test.mjs::hooks > inner > one"]
    );
    assert_eq!(frames.last().unwrap().payload["left_out"], 12);
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn a_filter_is_text_in_any_case_a_star_or_a_delimited_pattern() {
    for filter in [
        "HOOKS > INNER",
        "hooks*one",
        "/hooks > inner > o.e$/",
        "#^tests/.*::hooks#",
    ] {
        let output = run(
            "filter-forms",
            &fixture("fixture-node"),
            "tests/outcomes.test.mjs",
            Some(filter),
        );
        assert_outcomes(&output, &["pass"]);
        assert_eq!(
            frames(&output).last().unwrap().payload["left_out"],
            12,
            "{filter}"
        );
    }
}

#[test]
fn an_excluded_pattern_leaves_out_what_it_names_and_counts_it() {
    let runner = Runner::install(&scratch("exclude")).unwrap();
    let mut command = runner.command(
        "node",
        &fixture("fixture-node"),
        "tests/outcomes.test.mjs",
        None,
    );
    command.env(
        "CRUCIBLE_EXCLUDE_FILTER",
        "::outcomes >\u{1f}/^tests.*::each/",
    );
    let output = command.output().unwrap();
    let frames = frames(&output);
    assert_eq!(
        outcomes(&frames).into_keys().collect::<Vec<_>>(),
        ["tests/outcomes.test.mjs::hooks > inner > one"]
    );
    assert_eq!(frames.last().unwrap().payload["left_out"], 12);
}

#[test]
fn a_file_that_does_not_load_exits_2_with_no_events() {
    let output = run(
        "broken",
        &fixture("fixture-node"),
        "tests/broken.test.mjs",
        None,
    );
    assert_eq!(output.status.code(), Some(2));
    assert!(frames(&output).is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("did not load"));
}

#[test]
fn a_vue_single_file_component_runs_through_the_project_vite() {
    let root = fixture("fixture-vue");
    assert!(
        root.join("node_modules/vite").is_dir(),
        "install the fixture first: npm ci --prefix crates/js/tests/fixture-vue"
    );
    let output = run("vue", &root, "tests/Counter.test.ts", None);
    let got = outcomes(&frames(&output));
    assert_eq!(
        got.into_iter().collect::<Vec<_>>(),
        [
            (
                "tests/Counter.test.ts::Counter.vue > fails where the markup differs".to_owned(),
                "fail".to_owned()
            ),
            (
                "tests/Counter.test.ts::Counter.vue > renders its props through the project plugin and alias".to_owned(),
                "pass".to_owned()
            ),
        ]
    );
    assert_eq!(output.status.code(), Some(0));
}

/// What a pool of `jobs` built-in workers said running `files` on `root`.
fn pooled(test: &str, root: &Path, files: &[&str], jobs: usize) -> Vec<Said> {
    let runner = Runner::install(&scratch(test)).unwrap();
    let said = std::sync::Mutex::new(Vec::new());
    pool::run(
        || runner.worker("node", root, None),
        files.iter().map(|f| (*f).to_owned()).collect(),
        jobs,
        |s| said.lock().unwrap().push(s),
    );
    said.into_inner().unwrap()
}

/// Each file's done code, by file, in the order they were done.
fn dones(said: &[Said]) -> Vec<(String, Option<i32>)> {
    said.iter()
        .filter_map(|s| match s {
            Said::Done { file, code, .. } => Some((file.clone(), *code)),
            _ => None,
        })
        .collect()
}

fn pool_outcomes(said: &[Said]) -> Vec<(String, String)> {
    said.iter()
        .filter_map(|s| match s {
            Said::Event(f) if f.event == "test:finish" => Some((
                f.payload["id"].as_str().unwrap().to_owned(),
                f.payload["outcome"].as_str().unwrap().to_owned(),
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn a_worker_runs_file_after_file_each_in_a_module_graph_of_its_own() {
    let said = pooled(
        "fresh",
        &fixture("fixture-node"),
        &[
            "tests/isolated.test.mjs",
            "tests/isolated.test.mjs",
            "tests/typed.test.ts",
        ],
        1,
    );
    assert_eq!(
        dones(&said),
        [
            ("tests/isolated.test.mjs".to_owned(), Some(0)),
            ("tests/isolated.test.mjs".to_owned(), Some(0)),
            ("tests/typed.test.ts".to_owned(), Some(0)),
        ]
    );
    // The second run of the file counts from 1 again: its module is evaluated anew.
    assert!(
        pool_outcomes(&said)
            .iter()
            .all(|(_, outcome)| outcome == "pass")
    );
    assert!(!said.iter().any(|s| matches!(s, Said::Stray { .. })));
}

#[test]
fn a_test_that_calls_process_exit_errors_and_the_file_goes_on() {
    let said = pooled(
        "exits",
        &fixture("fixture-node"),
        &["tests/exits.test.mjs"],
        1,
    );
    assert_eq!(
        pool_outcomes(&said),
        [
            (
                "tests/exits.test.mjs::calls process.exit".to_owned(),
                "error".to_owned()
            ),
            (
                "tests/exits.test.mjs::runs after it".to_owned(),
                "pass".to_owned()
            ),
        ]
    );
    assert_eq!(dones(&said), [("tests/exits.test.mjs".to_owned(), Some(0))]);
}

#[test]
fn a_worker_that_dies_reports_its_file_and_a_fresh_one_runs_the_rest() {
    let said = pooled(
        "killed",
        &fixture("fixture-node"),
        &["tests/killed.test.mjs", "tests/typed.test.ts"],
        1,
    );
    assert_eq!(
        dones(&said),
        [
            ("tests/killed.test.mjs".to_owned(), None),
            ("tests/typed.test.ts".to_owned(), Some(0)),
        ]
    );
    let Some(Said::Done { stderr, .. }) = said
        .iter()
        .find(|s| matches!(s, Said::Done { code: None, .. }))
    else {
        unreachable!()
    };
    assert!(
        stderr.contains("the worker ended while it ran this file"),
        "{stderr}"
    );
}

#[test]
fn a_worker_that_cannot_start_reports_every_file_it_was_given() {
    let runner = Runner::install(&scratch("nonode")).unwrap();
    let said = std::sync::Mutex::new(Vec::new());
    pool::run(
        || runner.worker("/no/such/node", &fixture("fixture-node"), None),
        vec![
            "tests/typed.test.ts".to_owned(),
            "tests/isolated.test.mjs".to_owned(),
        ],
        2,
        |s| said.lock().unwrap().push(s),
    );
    let mut got = dones(&said.into_inner().unwrap());
    got.sort();
    assert_eq!(
        got,
        [
            ("tests/isolated.test.mjs".to_owned(), None),
            ("tests/typed.test.ts".to_owned(), None),
        ]
    );
}

#[test]
fn a_vue_worker_keeps_its_vite_server_across_files() {
    let root = fixture("fixture-vue");
    assert!(
        root.join("node_modules/vite").is_dir(),
        "npm ci --prefix crates/js/tests/fixture-vue"
    );
    let said = pooled(
        "vuepool",
        &root,
        &["tests/Counter.test.ts", "tests/Counter.test.ts"],
        1,
    );
    assert_eq!(
        dones(&said),
        [
            ("tests/Counter.test.ts".to_owned(), Some(0)),
            ("tests/Counter.test.ts".to_owned(), Some(0)),
        ]
    );
    assert_eq!(
        pool_outcomes(&said)
            .iter()
            .filter(|(_, o)| o == "pass")
            .count(),
        2
    );
}

fn link_dir(from: &Path, to: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(from, to).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_dir(from, to).unwrap();
}

fn write_project(root: &Path, files: &[(&str, &str)]) {
    for (path, text) in files {
        let file = root.join(path);
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(file, text).unwrap();
    }
}

fn run_with_config(test: &str, root: &Path, file: &str, config: &Path) -> Output {
    let runner = Runner::install(&scratch(test)).unwrap();
    runner
        .command("node", root, file, None)
        .env("CRUCIBLE_CONFIG_FILE", config)
        .output()
        .expect("node runs: the runner needs it on PATH")
}

#[test]
fn test_config_setup_globals_timeout_and_jsdom_apply() {
    let base = scratch("config");
    let root = base.join("project");
    write_project(
        &root,
        &[
            (
                "package.json",
                "{\"name\":\"config\",\"private\":true,\"type\":\"module\"}\n",
            ),
            (
                "setup.mjs",
                "import { beforeEach, expect } from 'vitest';\nbeforeEach(() => { globalThis.__hooked = (globalThis.__hooked ?? 0) + 1; });\nexpect.extend({ toBeHooked(received) { return { pass: received === globalThis.__hooked, message: () => 'not hooked' }; } });\n",
            ),
            (
                "node_modules/jsdom/package.json",
                "{\"name\":\"jsdom\",\"version\":\"0.0.0\",\"main\":\"index.cjs\"}\n",
            ),
            (
                "node_modules/jsdom/index.cjs",
                "class JSDOM { constructor() { const window = { document: { body: { textContent: 'stub' } }, location: { href: 'http://localhost:3000/' } }; window.window = window; this.window = window; } }\nmodule.exports = { JSDOM };\n",
            ),
            (
                "tests/config.test.mjs",
                "it('has globals, setup, the extended matcher and a dom', () => { expect(1).toBeHooked(); expect(document.body.textContent).toBe('stub'); expect(location.href).toBe('http://localhost:3000/'); globalThis.__mock = vi.fn(); globalThis.__mock(); });\nit('honours testTimeout', async () => { expect(globalThis.__mock).not.toHaveBeenCalled(); expect(1).toBe(1); await new Promise((resolve) => setTimeout(resolve, 150)); });\n",
            ),
        ],
    );
    let config = base.join("config.toml");
    std::fs::write(
        &config,
        "[js]\nsetupFiles = [\"./setup.mjs\"]\nglobals = true\ntestTimeout = 40\nenvironment = \"jsdom\"\nclearMocks = true\n",
    )
    .unwrap();
    let output = run_with_config("config-run", &root, "tests/config.test.mjs", &config);
    let got = outcomes(&frames(&output));
    let id = |name: &str| format!("tests/config.test.mjs::{name}");
    let expected: BTreeMap<String, String> = [
        ("has globals, setup, the extended matcher and a dom", "pass"),
        ("honours testTimeout", "error"),
    ]
    .into_iter()
    .map(|(name, outcome)| (id(name), outcome.to_owned()))
    .collect();
    assert_eq!(got, expected);
    let frames = frames(&output);
    let timed = frames
        .iter()
        .find(|f| f.event == "test:finish" && f.payload["id"] == id("honours testTimeout"))
        .unwrap();
    assert!(
        timed.payload["message"]
            .as_str()
            .unwrap()
            .contains("timed out after 40 ms"),
        "{:?}",
        timed.payload
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_bad_config_file_refuses_the_worker() {
    let base = scratch("bad-config");
    let root = base.join("project");
    write_project(
        &root,
        &[
            (
                "package.json",
                "{\"name\":\"bad\",\"private\":true,\"type\":\"module\"}\n",
            ),
            (
                "tests/one.test.mjs",
                "import { expect, it } from 'vitest';\nit('passes', () => { expect(1).toBe(1); });\n",
            ),
        ],
    );
    let config = base.join("config.toml");
    std::fs::write(&config, "[js]\nglobals = \"yes\"\n").unwrap();
    let output = run_with_config("bad-config-run", &root, "tests/one.test.mjs", &config);
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("globals must be true or false"), "{stderr}");
    assert!(frames(&output).is_empty());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn vite_loader_reads_test_config_and_mocks() {
    let vue = fixture("fixture-vue");
    let node_modules = vue.join("node_modules");
    if !node_modules.join("vite").is_dir() {
        // Same requirement as the other Vite fixture tests: install the fixture first.
        panic!("install the fixture first: npm ci --prefix crates/js/tests/fixture-vue");
    }
    let base = scratch("vite-config-mocks");
    let root = base.join("project");
    std::fs::create_dir_all(&root).unwrap();
    link_dir(&node_modules, &root.join("node_modules"));
    write_project(
        &root,
        &[
            (
                "package.json",
                "{\"name\":\"vite-config\",\"private\":true,\"type\":\"module\"}\n",
            ),
            ("setup.mjs", "globalThis.__setup = 'yes';\n"),
            (
                "src/math.ts",
                "export function add(a: number, b: number): number { return a + b; }\nexport const origin = 'real';\n",
            ),
            (
                "tests/config.test.ts",
                "import { add, origin } from '@probe/math.js';\nconst mocked = vi.hoisted(() => ({ add: vi.fn((a: number, b: number) => a + b + 10) }));\nvi.mock('@probe/math.js', () => ({ add: mocked.add, origin: 'mock' }));\nit('reads test config and mocks through vite', async () => { expect(__setup).toBe('yes'); expect(__PROBE__).toBe('defined'); expect(origin).toBe('mock'); expect(add(1, 2)).toBe(13); expect(mocked.add).toHaveBeenCalledWith(1, 2); const real = await vi.importActual('@probe/math.js') as { add(a: number, b: number): number }; expect(real.add(1, 2)).toBe(3); });\n",
            ),
        ],
    );
    let config = base.join("config.toml");
    std::fs::write(
        &config,
        "[js]\nglobals = true\nsetupFiles = [\"./setup.mjs\"]\ntestTimeout = 200\ndefine = { __PROBE__ = \"\\\"defined\\\"\" }\n\n[js.alias]\n\"@probe\" = \"./src\"\n",
    )
    .unwrap();
    let output = run_with_config(
        "vite-config-mocks-run",
        &root,
        "tests/config.test.ts",
        &config,
    );
    let got = outcomes(&frames(&output));
    assert_eq!(
        got.values().collect::<Vec<_>>(),
        ["pass"],
        "{got:?}\n{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert_eq!(output.status.code(), Some(0));
    let _ = std::fs::remove_dir_all(&base);
}
