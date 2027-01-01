//! crucible's PHP side: runs a PHP project's `.crucible.md` tests and reports.
//!
//! ```text
//! crucible [--root DIR] [--php BIN] [--jobs N] [--events FILE]
//!           [--filter PATTERN] [--changed[=REF]] [--related FILE]... [--coverage]
//!           [--observe-types] [--teamcity] [--testdox] [--testdox-text FILE]
//!           [--testdox-html FILE] [--testdox-summary FILE] [--log-otr FILE]
//!           [--format FORMAT] [--report FORMAT=PATH]... [--order-by ORDER]
//!           [--random-order-seed N] [--subscriber NAME]... [--view NAME] [PATH ...]
//! ```
//!
//! `--filter` runs the tests whose id matches (`runner/src/Filter.php`);
//! `--changed` and `--related` run the files that reach a change (`select`);
//! `--coverage` records the lines each test runs and judges the declared
//! targets (`coverage`); `--observe-types` records the types each source
//! function is called with and returns, and holds them to its phpdocs
//! (`observe`). The checks the root `crucible.toml` declares run before the
//! tests, in every run (`checks`). A run that declares a browser drives
//! Chromium for the tests that visit a page, each page served from its
//! test's own process (`browser`). What crucible keeps between runs lives
//! in `.crucible.cache` under the root.
//!
//! Each test file runs in a `php` of its own, as many at once as `--jobs`
//! (the machine's cores by default), the largest files first. A file that
//! calls `alone()` runs while no other file does (`Gate`). The root is
//! the project folder (the working folder by default); PATH is a test file
//! or a folder under it (`tests` by default). Tests are `*.crucible.md`
//! documents; the legacy inline `.php` dialect (`runner/src/Inline.php`) is
//! only discovered when `crucible.toml` names matching files under
//! `[scan] php`. A project with `vendor/autoload.php` has it loaded before
//! each file when `[php] bootstrap` declares it.
//!
//! The report says each check first, then names every test that did not
//! pass or skip, with its message, then the counts. `--events FILE` writes the whole run as one event
//! stream. The exit code is the rules': 0 when nothing the rules call a
//! defect happened, 1 when one did or a file did not load, 2 when the run
//! could not start.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{ExitCode, Stdio};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

mod args;
mod browser;
mod browser_a11y;
mod browser_cdp;
mod cache;
mod checks;
mod commands;
mod coverage;
mod declared;
mod js;
mod js_cache;
mod lock;
mod mcp;
mod observe;
pub mod one;
mod order;
mod paths;
mod plugins;
mod readers;
mod result_cache;
mod run_config;
mod run_report;
mod select;
mod types;
mod watch;
mod worker;
use args::{parse, test_ids_filter};
use commands::{
    cache_directory, migrate_config, mutate, mutation_index, print_config, print_schema,
    root_from_args, tree_stamp,
};
use declared::Declared;
use watch::Watch;
use worker::*;

use crucible_events::{Frame, Writer};
use crucible_php::{Asked, Declarations, Runner, discover_with};
use crucible_rules::rules;
use serde_json::{Map, Value};

const USAGE: &str = "usage: cargo-crucible [--root DIR] [--php BIN] [--jobs N] [--parallel N] [--events FILE] \
                     [--filter PATTERN] [--exclude-filter PATTERN]... [--shard M/N] [--dirty] \
                     [--changed[=REF]] [--related FILE]... [--coverage] [--min PERCENT] \
                     [--coverage-clover FILE] [--coverage-openclover FILE] \
                     [--coverage-cobertura FILE] [--coverage-crap4j FILE] [--observe-types] \
                     [--update-snapshots] [--phpstan-init] [--watch] [--last-failed] \
                     [--fail-on-skipped] [--fail-on-flaky] [--fail-on-all-issues] [--profile] \
                     [--no-fail-on-empty-test-suite] [--run-test-id ID] \
                     [--repeat N] [--retries N] [--stop-on-failure] \
                     [--test-id-filter-file FILE] [--test-files-file FILE] [--teamcity] [--testdox] \
                     [--testdox-text FILE] [--testdox-html FILE] [--testdox-summary FILE] \
                     [--log-otr FILE] [--format FORMAT] [--report FORMAT=PATH]... [--order-by ORDER] \
                     [--random-order-seed N] [--subscriber NAME]... [--view NAME] [--config FILE] \
                     [--no-config] [--only php,js] [--no-gate] \
                     [--tag TAG]... [--exclude-tag TAG]... [--ref KEY=VALUE]... \
                     [--exclude-ref KEY=VALUE]... [--group G]... [--exclude-group G]... \
                     [--list-tests | --list-test-ids | --list-test-files | --list-tests-json] \
                     [--no-cache] [--lock-timeout SECONDS] [--capabilities] [PATH ...]";

/// What crucible keeps between runs, under the root.
const CACHE: &str = ".crucible.cache";

struct Options {
    root: PathBuf,
    php: String,
    jobs: usize,
    events: Option<PathBuf>,
    filter: Option<String>,
    exclude_filter: Vec<String>,
    changed: Option<String>,
    related: Vec<PathBuf>,
    last_failed: bool,
    coverage: bool,
    observe: bool,
    shard: Option<(usize, usize)>,
    repeat: usize,
    retries: usize,
    stop_on_failure: bool,
    fail_on_skipped: bool,
    fail_on_flaky: bool,
    fail_on_all_issues: bool,
    no_fail_on_empty: bool,
    profile: bool,
    update_snapshots: bool,
    phpstan_init: bool,
    watch: bool,
    coverage_min: Option<f64>,
    coverage_outputs: BTreeMap<String, PathBuf>,
    test_files_file: Option<PathBuf>,
    run_ids: Vec<String>,
    /// The lib's readers the command line asks for (`readers`).
    readers: readers::Asked,
    /// The run reports it asks for (`run_report`).
    report: run_report::Asked,
    /// The order the files run in (`order`).
    order: order::Asked,
    /// The plugins it feeds the run (`plugins`).
    plugins: plugins::Asked,
    paths: Vec<PathBuf>,
    config: Option<PathBuf>,
    no_config: bool,
    /// The sides to run; empty means every side the project declares.
    only: Vec<String>,
    /// Run the tests even when a gating check fails (for diagnostics).
    no_gate: bool,
    tags: Vec<String>,
    exclude_tags: Vec<String>,
    refs: Vec<String>,
    exclude_refs: Vec<String>,
    groups: Vec<String>,
    exclude_groups: Vec<String>,
    capabilities: bool,
    list: Option<ListKind>,
    line: Option<u64>,
    no_cache: bool,
    lock_timeout: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ListKind {
    Tests,
    Ids,
    Files,
    Json,
}

/// What every runner of the run is asked, beside the declarations.
struct Asks {
    filter: Option<String>,
    /// The folder the runners write their coverage to.
    coverage: Option<PathBuf>,
    /// The folder the runners write the types they observed to.
    observe: Option<PathBuf>,
    /// The PHP settings that load the coverage driver.
    driver: Vec<(String, String)>,
    /// The run's browser, when it declares one.
    browsers: Option<Arc<browser::Browsers>>,
    /// The run's shared memo folder.
    memo: PathBuf,
    /// Selection criteria JSON passed to PHP runners.
    selection: Option<String>,
    repeat: usize,
    retries: usize,
    stop_on_failure: bool,
    shard: Option<(usize, usize)>,
}

/// What a worker tells the main thread.
enum Message {
    /// An event a runner wrote.
    Event(Frame),
    /// A line on a runner's stdout that is no event.
    Stray { file: String, line: String },
    /// A runner ended: its exit code (none when it could not start or was
    /// killed by a signal) and what it wrote to stderr.
    Ended {
        file: String,
        code: Option<i32>,
        stderr: String,
    },
}

/// The PHP side's command: what `crucible` runs in a PHP project.
pub fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().skip(1).any(|arg| arg == "mcp") {
        return ExitCode::from(mcp::serve(root_from_args(&args)));
    }
    if let Some(sub) = args.get(1).map(String::as_str) {
        match sub {
            "extensions" => {
                println!("report formats: human, agent, json, markdown, junit, sarif, ndjson, pdf");
                println!(
                    "progress views: auto, map, map-fullscreen, plain, console, console-fullscreen"
                );
                println!("plugins: declared in crucible.toml under `plugins`");
                return ExitCode::SUCCESS;
            }
            "config" => return print_config(&args),
            "schema" => return print_schema(&args),
            "migrate-config" => return migrate_config(&args),
            "mutation-index" => return mutation_index(&args),
            "mutate" => return mutate(&args),
            "flakes" => {
                println!(
                    "flakes: use --order-by random with --random-order-seed, or run the suite repeatedly"
                );
                return ExitCode::SUCCESS;
            }
            _ => {}
        }
    }
    let watch = args.iter().any(|arg| arg == "--watch");
    if !watch {
        return finish(run());
    }
    loop {
        let code = run();
        let root = root_from_args(&args);
        let cache = cache_directory(&root, &args);
        let before = tree_stamp(&root, Some(&cache));
        let exit = match &code {
            Ok(code) => *code,
            Err(why) => {
                eprintln!("crucible: {why}");
                2
            }
        };
        if exit == 2 && before.is_none() {
            return ExitCode::from(2);
        }
        loop {
            thread::sleep(Duration::from_millis(300));
            if tree_stamp(&root, Some(&cache)) != before {
                break;
            }
        }
    }
}

fn finish(result: Result<u8, String>) -> ExitCode {
    match result {
        Ok(code) => ExitCode::from(code),
        Err(why) => {
            eprintln!("crucible: {why}");
            ExitCode::from(2)
        }
    }
}

/// Writes the run report, when the command line asks for one.
fn write_report(
    options: &Options,
    declared: &Declared,
    steps: Vec<crucible_report::run::Step>,
) -> Result<(), String> {
    if !options.report.any() {
        return Ok(());
    }
    let report = run_report::report(steps);
    run_report::write(
        &options.report,
        &report,
        &options.root,
        &declared.plugins,
        &mut io::stdout(),
    )
}

/// `run:start` followed by every check's result.
fn emit_run_header<W: Write>(
    stream: &mut Option<Writer<W>>,
    files: usize,
    jobs: usize,
    declared: &Declared,
    checked: &[checks::Finished],
) -> Result<(), String> {
    emit(
        stream,
        "run:start",
        run_start_payload(files, jobs, declared),
    )?;
    for check in checked {
        emit(stream, "check:finish", check_payload(check))?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn run_type_tests<W: Write>(
    options: &Options,
    runner: &Runner,
    declared: &Declared,
    paths: &[PathBuf],
    cache: &Path,
    stream: &mut Option<Writer<W>>,
    readers: &mut readers::Readers,
    history: &mut crucible_rules::history::History,
    tally: &mut Tally,
) -> Result<usize, String> {
    let type_paths: Vec<String> = paths
        .iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    let phpstan = declared.checks.values().find_map(|check| match check {
        crate::declared::Check::Phpstan {
            configuration,
            memory_limit,
            ..
        } => Some((configuration.as_str(), memory_limit.as_deref())),
        _ => None,
    });
    let (results, counted) = types::run(
        runner,
        &options.php,
        &options.root,
        cache,
        &type_paths,
        phpstan.map(|(configuration, _)| configuration),
        phpstan.and_then(|(_, memory_limit)| memory_limit),
    );
    if counted == 0 && results.is_empty() {
        return Ok(0);
    }
    let mut type_counts: BTreeMap<&str, u64> = BTreeMap::new();
    emit(stream, "suite:start", [("file", Value::from("types"))])?;
    for result in results {
        let id = result.id;
        emit(stream, "test:start", [("id", Value::from(id.clone()))])?;
        emit(
            stream,
            "test:finish",
            [
                ("id", Value::from(id.clone())),
                ("outcome", Value::from(result.outcome)),
                ("duration", Value::from(0.0)),
                ("message", Value::from(result.message.clone())),
            ],
        )?;
        readers.test(&id, result.outcome);
        history.record(&id, result.outcome, Some(0.0), false);
        *type_counts.entry(result.outcome).or_default() += 1;
        tally.finished(id, result.outcome.to_owned(), result.message);
    }
    let counts: Map<String, Value> = type_counts
        .into_iter()
        .map(|(k, v)| (k.to_owned(), Value::from(v)))
        .collect();
    emit_suite_finish(stream, "types", counts, 0)?;
    Ok(counted)
}

#[allow(clippy::too_many_arguments)]
fn finish_test_summary(
    options: &Options,
    tally: &mut Tally,
    checked: &[checks::Finished],
    checks_failed: u8,
    files: usize,
    duration: f64,
    flaky_seen: bool,
) -> Result<(u8, bool, Vec<u8>), String> {
    let mut said = Vec::new();
    tally
        .report(&mut said, files, duration)
        .map_err(|e| e.to_string())?;
    let mut code = tally.exit_code().max(checks_failed);
    let mut tests_failed = tally.exit_code() == 1;
    if (options.fail_on_skipped || options.fail_on_all_issues)
        && tally.counts.get("skip").copied().unwrap_or(0) > 0
    {
        code = code.max(1);
        tests_failed = true;
        writeln!(said, "selected tests were skipped").map_err(|e| e.to_string())?;
    }
    if (options.fail_on_flaky || options.fail_on_all_issues) && flaky_seen {
        code = code.max(1);
        tests_failed = true;
        writeln!(said, "tests passed after a retry").map_err(|e| e.to_string())?;
    }
    if !options.no_fail_on_empty && tally.counts.is_empty() {
        code = code.max(1);
        tests_failed = true;
        writeln!(said, "no tests ran").map_err(|e| e.to_string())?;
    }
    if checks_failed == 1 {
        let failed = checked
            .iter()
            .filter(|check| check.outcome != "pass")
            .count();
        writeln!(said, "{failed} of {} checks did not pass", checked.len())
            .map_err(|e| e.to_string())?;
    }
    if let Some(filter) = &options.filter
        && tally.counts.is_empty()
    {
        writeln!(said, "No test matches the filter {filter:?}.").map_err(|e| e.to_string())?;
        if !options.no_fail_on_empty {
            code = code.max(1);
            tests_failed = true;
        }
    }
    Ok((code, tests_failed, said))
}

fn run_coverage_step(
    options: &Options,
    declared: &Declared,
    cache: &Path,
    files: &[String],
    js_files: &[String],
) -> Result<(bool, Vec<u8>), String> {
    let dir = cache.join("coverage.tmp");
    let mut said = Vec::new();
    js::coverage_artifacts(&dir, &options.root, js_files, &declared.source)?;
    let covered: Vec<String> = files.iter().chain(js_files).cloned().collect();
    let met = match coverage::Merged::read(&dir, &covered) {
        Ok(merged) => {
            merged.write(cache, &options.root)?;
            merged
                .write_reports(&options.coverage_outputs, &options.root)
                .map_err(|e| e.to_string())?;
            cache::index(cache)?;
            let mut met = merged
                .report(&mut said, &options.root, declared)
                .map_err(|e| e.to_string())?;
            if let Some(min) = options.coverage_min {
                let (hit, all) = merged.totals();
                let total = if all == 0 {
                    0.0
                } else {
                    (hit as f64 * 10_000.0 / all as f64).floor() / 100.0
                };
                if total < min {
                    met = false;
                    writeln!(
                        said,
                        "  total          {total:>7.2}%  under --min {min:.2}%"
                    )
                    .map_err(|e| e.to_string())?;
                }
            }
            met
        }
        Err(why) => {
            writeln!(said, "Coverage: {why}").map_err(|e| e.to_string())?;
            false
        }
    };
    let _ = fs::remove_dir_all(&dir);
    Ok((met, said))
}

fn run() -> Result<u8, String> {
    let mut options = parse(std::env::args().skip(1))?;
    if options.capabilities {
        let capabilities = serde_json::json!({
            "name": "cargo-crucible",
            "version": env!("CARGO_PKG_VERSION"),
            "sides": ["php", "js"],
            "selection": {
                "sides": ["php", "js"],
                "tags": true,
                "refs": true,
                "groups": true,
                "filter": true,
                "changed": true,
                "related": true
            },
            "formats": ["human", "agent", "json", "markdown", "junit", "sarif", "ndjson", "pdf"],
            "views": ["auto", "map", "map-fullscreen", "plain", "console", "console-fullscreen"],
            "outcomes": ["pass", "fail", "error", "skip", "risky", "cached"],
            "checks": {"tools": ["command", "phpstan", "phpcpd"], "gate": true},
            "frontmatter": true,
            "schema": {"config": true, "frontmatter": true},
            "jsRunners": {"builtIn": true, "named": true, "perFile": true},
            "memo": true,
            "fixtures": true,
            "cache": true,
            "locks": true,
            "mcp": true
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&capabilities).map_err(|e| e.to_string())?
        );
        return Ok(0);
    }
    let started = Instant::now();

    let declared = Arc::new(if options.no_config {
        Declared::default()
    } else {
        Declared::read_config(&options.root, options.config.as_deref())?
    });
    let config_file = if options.no_config {
        None
    } else {
        crucible_rules::config::find(&options.root, options.config.as_deref())
            .map_err(|e| format!("the configuration: {e}"))?
    };
    let legacy = crucible_rules::frontmatter::legacy_declaration_keys(&options.root);
    if !legacy.is_empty() {
        let _ = writeln!(
            io::stderr(),
            "crucible: warning: root crucible.md still has run declaration keys ({}) — move them to crucible.toml; crucible.md is scope/context only",
            legacy.join(", ")
        );
    }
    run_report::refuse_unknown(&options.report, &declared.plugins)?;
    let wants = |side: &str| options.only.is_empty() || options.only.iter().any(|s| s == side);
    let php_side = wants("php");
    let js_side = wants("js");
    let source: Vec<&str> = declared.source.iter().map(String::as_str).collect();
    let configured_paths = if options.paths.is_empty() {
        declared
            .tests
            .clone()
            .map(|paths| paths.into_iter().map(PathBuf::from).collect::<Vec<_>>())
            .unwrap_or_else(|| vec![PathBuf::from("tests")])
    } else {
        options.paths.clone()
    };
    let mut paths = configured_paths.clone();
    // The JavaScript side's files, under the same paths; a JavaScript test file is its alone.
    let mut js_files = Vec::new();
    if js_side && declared.js.is_some() {
        js::collect_many(
            &options.root,
            &configured_paths,
            &mut js_files,
            &declared.scan.js,
        );
        js::scan(&options.root, &declared.scan.js, &mut js_files);
        js_files.sort();
        js_files.dedup();
        if let Some(js) = &declared.js {
            js::filter(&mut js_files, &js.test);
        }
        // A script named as a path is the JavaScript side's, test file or not
        // (a helper, a setup file): never a PHP test file.
        paths.retain(|path| {
            !(options.root.join(path).is_file() && crucible_js::is_script(&path.to_string_lossy()))
        });
    }
    let mut files = if !php_side || paths.is_empty() {
        Vec::new()
    } else {
        discover_with(&options.root, &paths, &source, &declared.scan.php)
            .map_err(|e| e.to_string())?
    };
    if let Some(list) = &options.test_files_file {
        let text = fs::read_to_string(list).map_err(|e| format!("{}: {e}", list.display()))?;
        let wanted: Vec<String> = text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(|line| line.replace('\\', "/").trim_start_matches("./").to_owned())
            .collect();
        files.retain(|file| wanted.contains(file));
        js_files.retain(|file| wanted.contains(file));
    }
    if files.is_empty() && js_files.is_empty() {
        if options.only.is_empty() {
            return Err(format!(
                "no test file under the paths given: no *{}",
                crucible_php::SUFFIX
            ));
        }
        return Err(format!(
            "no test file for the selected sides ({}) under the paths given",
            options.only.join(", ")
        ));
    }
    let php_version = if !files.is_empty() {
        crucible_php::php_version(&options.php)?
    } else {
        String::new()
    };
    let mut js_groups = Vec::new();
    let mut js_contexts = BTreeMap::new();
    let mut node_versions: BTreeMap<String, String> = BTreeMap::new();
    if !js_files.is_empty() {
        let declared_js = declared.js.as_ref().expect("JavaScript files imply [js]");
        js_contexts = js::contexts(&options.root, &js_files)?;
        js_groups = js::groups_with(declared_js, &js_files, &js_contexts)?;
        for group in &js_groups {
            if !node_versions.contains_key(&group.node) {
                let version = crucible_js::node_version(&group.node)?;
                node_versions.insert(group.node.clone(), version);
            }
        }
    }
    // The run's own text: stdout, or stderr when stdout is a report's.
    let mut human: Box<dyn Write> = if options.report.machine() {
        Box::new(io::stderr())
    } else {
        Box::new(io::stdout())
    };
    let say = |human: &mut Box<dyn Write>, line: &str| -> Result<(), String> {
        writeln!(human, "{line}").map_err(|e| e.to_string())
    };
    if options.list.is_none() {
        say(&mut human, &format!("crucible: {declared}"))?;
    }
    let runner = Runner::install(&std::env::temp_dir()).map_err(|e| format!("the runner: {e}"))?;
    let bootstrap = declared
        .bootstrap
        .as_ref()
        .map(|path| options.root.join(path));
    let cache = match declared.cache_directory.as_deref().unwrap_or(CACHE) {
        path if Path::new(path).is_absolute() => PathBuf::from(path),
        path => options.root.join(path),
    };
    fs::create_dir_all(&cache).map_err(|e| format!("{}: {e}", cache.display()))?;
    if let Some(note) = cache::claim(&cache)? {
        say(&mut human, &format!("crucible: {note}"))?;
    }
    let mut history = order::load(&cache);
    if options.last_failed {
        options.run_ids = history
            .tests
            .iter()
            .filter(|(_, entry)| {
                matches!(
                    entry.outcomes.first().map(String::as_str),
                    Some("fail" | "error" | "risky")
                )
            })
            .map(|(id, _)| id.clone())
            .collect();
        if !options.run_ids.is_empty() {
            options.filter = Some(test_ids_filter(&options.run_ids));
        }
    }

    if options.phpstan_init {
        let dir = cache.join("phpstan-runner");
        let _ = fs::remove_dir_all(&dir);
        copy_dir(runner.dir(), &dir).map_err(|e| format!("phpstan-init: {e}"))?;
        let runner_in_root = cache
            .strip_prefix(&options.root)
            .unwrap_or(&cache)
            .join("phpstan-runner");
        let runner_in_root = runner_in_root.to_string_lossy().replace('\\', "/");
        let config = format!("includes:\n    - {runner_in_root}/phpstan/extension.neon\n");
        fs::write(options.root.join("phpstan-crucible.neon"), config)
            .map_err(|e| format!("phpstan-init: {e}"))?;
        say(
            &mut human,
            &format!(
                "crucible: wrote phpstan-crucible.neon; include it in phpstan.neon and run PHPStan with --autoload-file={runner_in_root}/phpstan/autoload.php"
            ),
        )?;
        return Ok(0);
    }

    let has_phpstan = declared
        .checks
        .values()
        .any(|check| matches!(check, crate::declared::Check::Phpstan { .. }));
    let project_snapshot = (options.list.is_none()
        && !options.no_cache
        && (!files.is_empty() || has_phpstan))
        .then(|| {
            result_cache::ProjectSnapshot::new(
                &options.root,
                &declared.source,
                declared.browser.is_some(),
            )
        });
    let checked = if options.list.is_some() {
        Vec::new()
    } else {
        checks::run(
            &declared.checks,
            &runner,
            &options.php,
            &options.root,
            bootstrap.as_deref(),
            &php_version,
            &cache,
            !options.no_cache,
            project_snapshot
                .as_ref()
                .map(result_cache::ProjectSnapshot::php),
        )
    };
    checks::report(&mut human, &checked).map_err(|e| e.to_string())?;
    let mut steps: Vec<_> = checked.iter().map(run_report::check).collect();
    let checks_failed = u8::from(checked.iter().any(|check| check.outcome != "pass"));
    let gated: Vec<&str> = checked
        .iter()
        .filter(|check| check.gate && check.outcome != "pass")
        .map(|check| check.name.as_str())
        .collect();
    if !gated.is_empty() && !options.no_gate {
        let note = format!(
            "tests not run: gate check {} did not pass",
            gated.join(", ")
        );
        say(&mut human, &format!("crucible: {note}"))?;
        if let Some(path) = &options.events {
            let file = File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
            let mut stream = Some(Writer::new(file));
            emit_run_header(&mut stream, 0, 0, &declared, &checked)?;
            emit(
                &mut stream,
                "run:finish",
                vec![
                    ("duration", Value::from(started.elapsed().as_secs_f64())),
                    ("counts", Value::Object(Map::new())),
                    ("complete", Value::from(false)),
                ],
            )?;
        }
        if options.report.any() {
            steps.push(crucible_report::run::Step::skipped("tests", &note, 0));
            write_report(&options, &declared, steps)?;
        }
        return Ok(1);
    }

    if options.changed.is_some() || !options.related.is_empty() {
        let mut change = match &options.changed {
            Some(reference) => select::changed(&options.root, reference)?,
            None => select::Change::default(),
        };
        let named = select::related(&options.root, &options.related);
        change.files.extend(named.files);
        change.deleted.extend(named.deleted);
        change.outside += named.outside;
        let selection = select::select(
            &runner,
            &options.php,
            &options.root,
            &declared,
            &cache,
            &files,
            &change,
        )?;
        // The PHP selection's notes, when the run has PHP files to select.
        if !files.is_empty() {
            for note in &selection.notes {
                say(&mut human, &format!("crucible: {note}"))?;
            }
        }
        if !js_files.is_empty() {
            let (scope, note) = js::impact(
                &options.root,
                &change,
                select::widens(&declared, &change).is_some(),
                &js_files,
            );
            say(&mut human, &format!("crucible: {note}"))?;
            js_files = scope;
            if !js_files.is_empty() {
                let declared_js = declared.js.as_ref().expect("JavaScript files imply [js]");
                let selected: BTreeSet<&str> = js_files.iter().map(String::as_str).collect();
                js_contexts.retain(|file, _| selected.contains(file.as_str()));
                js_groups = js::groups_with(declared_js, &js_files, &js_contexts)?;
            } else {
                js_contexts.clear();
                js_groups.clear();
            }
        }
        if selection.files.is_empty() && js_files.is_empty() {
            let none = "No tests are affected by the given changes.";
            say(&mut human, none)?;
            if options.report.any() {
                steps.push(crucible_report::run::Step::skipped("tests", none, 0));
                write_report(&options, &declared, steps)?;
            }
            return Ok(checks_failed);
        }
        if !files.is_empty() {
            say(
                &mut human,
                &format!(
                    "crucible: {} of {} test files reach the change",
                    selection.files.len(),
                    files.len()
                ),
            )?;
        }
        files = selection.files;
    }

    let selection = if options.tags.is_empty()
        && options.exclude_tags.is_empty()
        && options.refs.is_empty()
        && options.exclude_refs.is_empty()
        && options.groups.is_empty()
        && options.exclude_groups.is_empty()
    {
        None
    } else {
        Some(
            serde_json::json!({
                "tags": options.tags,
                "exclude_tags": options.exclude_tags,
                "refs": options.refs,
                "exclude_refs": options.exclude_refs,
                "groups": options.groups,
                "exclude_groups": options.exclude_groups,
            })
            .to_string(),
        )
    };
    let selection_json = selection.clone();
    if let Some(kind) = options.list {
        if files.is_empty() {
            return Err(
                "listing covers the PHP side and this selection has no PHP test file".to_owned(),
            );
        }
        return list_tests(
            &options,
            &runner,
            bootstrap.as_deref(),
            &declared,
            selection_json.as_deref(),
            &files,
            kind,
        );
    }

    if js_groups.iter().any(|group| group.script.is_some())
        && (options.repeat != 1
            || options.retries != 0
            || options.stop_on_failure
            || options.shard.is_some())
    {
        return Err(
            "--repeat, --retries, --stop-on-failure and --shard require the built-in JavaScript runner"
                .to_owned(),
        );
    }

    // Result caching stores clean pass/skip outcomes per file. Runs whose
    // output includes side effects (coverage, snapshots, observation, watch)
    // are never cached. Selection by tags/refs/groups and declared browsers
    // are: the selection is part of the key, and a browser run also hashes
    // the project's frontend assets. Filters keep their own left-out counts,
    // so they stay uncached.
    let cache_enabled = !options.no_cache
        && !options.update_snapshots
        && options.shard.is_none()
        && !options.stop_on_failure
        && options.repeat == 1
        && options.retries == 0
        && !options.coverage
        && !options.observe
        && !options.watch
        && options.filter.is_none()
        && options.exclude_filter.is_empty()
        && options.run_ids.is_empty()
        && options.test_files_file.is_none()
        && options.line.is_none()
        && options.order.by.is_none();
    let result_cache = Arc::new(result_cache::ResultCache::prepare(
        &options.root,
        &cache,
        &runner,
        &options.php,
        bootstrap.as_deref(),
        options.config.as_deref(),
        &declared,
        &files,
        &php_version,
        selection_json.as_deref().unwrap_or(""),
        cache_enabled,
        project_snapshot.as_ref(),
    ));
    let memo_dir = cache.join("memo").join(format!(
        "{}-{}",
        std::process::id(),
        started.elapsed().as_nanos()
    ));
    fs::create_dir_all(&memo_dir).map_err(|e| format!("{}: {e}", memo_dir.display()))?;
    let asks = Asks {
        filter: options.filter.clone(),
        coverage: if options.coverage {
            Some(coverage::prepare(&cache)?)
        } else {
            None
        },
        observe: if options.observe {
            Some(observe::prepare(&cache)?)
        } else {
            None
        },
        // The PHP driver only when PHP files run: V8 covers the JavaScript side.
        driver: if options.coverage && !files.is_empty() {
            coverage::driver(&options.php)?
        } else {
            Vec::new()
        },
        browsers: declared.browser.as_ref().map(|_| {
            Arc::new(browser::Browsers::new(
                &options.root,
                declared.browser_backend,
                declared.browser_executable.as_deref(),
                declared.browser_headed,
                declared.browser_devtools,
                declared.browser_endpoint.as_deref(),
            ))
        }),
        memo: memo_dir.clone(),
        selection,
        repeat: options.repeat,
        retries: options.retries,
        stop_on_failure: options.stop_on_failure,
        shard: options.shard,
    };

    // The event stream: the `--events` file, and each plugin fed it.
    let replaced = if options.report.machine() {
        Some("--format")
    } else if options.readers.teamcity {
        Some("--teamcity")
    } else if options.readers.testdox {
        Some("--testdox")
    } else {
        None
    };
    let mut targets = plugins::start(&options.plugins, &declared.plugins, &options.root, replaced)?;
    if let Some(path) = &options.events {
        targets.insert(
            0,
            Box::new(BufWriter::new(
                File::create(path).map_err(|e| format!("{}: {e}", path.display()))?,
            )),
        );
    }
    let mut stream = (!targets.is_empty()).then(|| Writer::new(plugins::Tee(targets)));
    let mut readers = readers::Readers::open(&options.readers, &options.root)?;
    readers.start();
    // The JavaScript result cache reuses clean per-file outcomes. A single
    // side-wide lock keeps two concurrent runs from executing the same
    // JavaScript files; after waiting, this run reads what the first saved.
    let js_cache_enabled = cache_enabled && !js_files.is_empty();
    let mut js_cache_lock = if js_cache_enabled {
        lock::acquire(&cache, "js-side", Some(options.lock_timeout))?
    } else {
        None
    };
    let js_cache: Option<Arc<js_cache::JsResultCache>> = if js_cache_lock.is_some() {
        Some(Arc::new(js_cache::JsResultCache::prepare(
            &options.root,
            &cache,
            declared.js.as_ref().expect("JavaScript files imply [js]"),
            options.config.as_deref(),
            &js_contexts,
            &js_groups,
            &node_versions,
            true,
        )))
    } else {
        None
    };
    let mut cached_js: Vec<(String, Vec<result_cache::CachedTest>)> = Vec::new();
    if let Some(js_cache) = js_cache.as_ref() {
        for file in &js_files {
            if let Some(tests) = js_cache.hit(file) {
                cached_js.push((file.clone(), tests));
            }
        }
    }
    if !cached_js.is_empty() {
        let cached: BTreeSet<&str> = cached_js.iter().map(|(file, _)| file.as_str()).collect();
        for group in &mut js_groups {
            group.files.retain(|file| !cached.contains(file.as_str()));
        }
        js_groups.retain(|group| !group.files.is_empty());
    }
    let js_to_run: usize = js_groups.iter().map(|group| group.files.len()).sum();
    let (php_jobs, js_jobs) = split_jobs(options.jobs, files.len(), js_to_run);
    let jobs = php_jobs + js_jobs;
    emit_run_header(
        &mut stream,
        files.len() + js_files.len(),
        jobs,
        &declared,
        &checked,
    )?;

    // Largest first, which keeps the workers even, unless an order is asked for.
    let size = |file: &String| fs::metadata(options.root.join(file)).map_or(0, |m| m.len());
    let mut queued = files.clone();
    queued.sort_by_cached_key(|file| std::cmp::Reverse(size(file)));
    if let Some(by) = &options.order.by {
        let seed = options.order.seed.unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_nanos() as u64)
        });
        queued = order::arrange(queued, by, seed, &history)?;
        let seed = if by == "random" {
            format!(", seed {seed}")
        } else {
            String::new()
        };
        say(
            &mut human,
            &format!("crucible: the files run in the order {by}{seed}"),
        )?;
    }

    // The map while the run goes (`crucible_ui`): on a terminal that redraws,
    // unless stdout is a report's, TeamCity's, testdox's or a plugin view's.
    let fullscreen = match (replaced, options.plugins.view.as_deref()) {
        (None, None | Some("auto" | "map")) => Some(false),
        (None, Some("map-fullscreen")) => Some(true),
        _ => None,
    };
    let mut live = fullscreen.and_then(|fullscreen| {
        let expected = if options.filter.is_some() {
            None
        } else {
            expected_tests(&history, queued.iter().chain(&js_files))
        };
        crucible_ui::live::Live::open(fullscreen, &brand(&files, &js_files), expected)
    });
    // Each finished test, for the tree the map leaves behind it.
    let mut finished_tests: Vec<(String, String, f64)> = Vec::new();
    let mut flaky_seen = false;

    let asks = Arc::new(asks);
    // The JavaScript runner is installed before any worker starts, so an
    // installation error cannot leave a PHP worker running with no consumer.
    let js_runner = (js_jobs > 0)
        .then(|| crucible_js::Runner::install(&std::env::temp_dir()))
        .transpose()
        .map_err(|e| format!("the JavaScript runner: {e}"))?;
    let php_rx = (php_jobs > 0).then(|| {
        start(
            &options,
            &runner,
            bootstrap,
            &declared,
            &asks,
            queued,
            php_jobs,
            cache.clone(),
            Arc::clone(&result_cache),
        )
    });
    let js_rx: Vec<_> = match js_runner.as_ref() {
        Some(js_runner) if !js_groups.is_empty() => {
            let meta_file = js::write_meta(&cache, &js_contexts)?;
            let count = js_groups.len();
            let base = js_jobs / count;
            let extra = js_jobs % count;
            js_groups
                .iter()
                .enumerate()
                .map(|(index, group)| {
                    let jobs = (base + usize::from(index < extra)).max(1);
                    let start = js::Start {
                        runner: js_runner,
                        root: &options.root,
                        filter: options.filter.as_deref(),
                        script: group.script.as_deref(),
                        node: &group.node,
                        compile_cache: cache.join("node-compile"),
                        coverage: asks.coverage.clone(),
                        meta_file: meta_file.clone(),
                        config_file: config_file.clone(),
                        update_snapshots: options.update_snapshots,
                        repeat: options.repeat,
                        retries: options.retries,
                        stop_on_failure: options.stop_on_failure,
                        shard: options.shard,
                        result_cache: js_cache.clone(),
                    };
                    js::start(&start, group.files.clone(), jobs)
                })
                .collect()
        }
        _ => Vec::new(),
    };
    // PHP and JavaScript workers run together; one channel carries both streams
    // to the single consumer, which owns the tally, history, stream and map.
    let (tx, rx) = mpsc::channel();
    let cached_js_rx = {
        let (tx, rx) = mpsc::channel();
        for (file, tests) in cached_js {
            emit_cached(&tx, &file, tests);
        }
        rx
    };
    let forwarders: Vec<_> = php_rx
        .into_iter()
        .chain(js_rx)
        .chain(std::iter::once(cached_js_rx))
        .map(|source| {
            let tx = tx.clone();
            thread::spawn(move || {
                for message in source {
                    if tx.send(message).is_err() {
                        break;
                    }
                }
            })
        })
        .collect();
    drop(tx);
    let mut tally = Tally::default();
    let keep_finished = live.is_some() || options.profile;
    // What the workers say, PHP's and JavaScript's, into the stream and the tally.
    let mut consume = |rx: &mpsc::Receiver<Message>| -> Result<(), String> {
        loop {
            let message = match rx.recv_timeout(Duration::from_millis(250)) {
                Ok(message) => message,
                // Nothing said: the map's clock still moves.
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if let Some(live) = live.as_mut() {
                        live.tick();
                    }
                    continue;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            };
            match message {
                Message::Event(frame) => {
                    if stream.is_some() {
                        emit(&mut stream, &frame.event, frame.payload.clone())?;
                    }
                    let text = |field: &str| frame.payload.get(field).and_then(Value::as_str);
                    if frame.event == "test:start"
                        && let Some(live) = live.as_mut()
                    {
                        live.started(text("id").unwrap_or_default());
                    }
                    if frame.event == "suite:finish" {
                        tally.suite_finish(&frame);
                    }
                    if frame.event == "test:finish" {
                        let event_flaky = frame
                            .payload
                            .get("flaky")
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                        let (id, outcome) = (
                            text("id").unwrap_or_default(),
                            text("outcome").unwrap_or_default(),
                        );
                        let flaky = event_flaky && outcome == "pass";
                        flaky_seen |= flaky;
                        readers.test(id, outcome);
                        let duration = frame.payload.get("duration").and_then(Value::as_f64);
                        history.record(id, outcome, duration, flaky);
                        if let Some(live) = live.as_mut() {
                            live.finished(outcome);
                        }
                        if keep_finished {
                            finished_tests.push((
                                id.to_owned(),
                                outcome.to_owned(),
                                duration.unwrap_or(0.0),
                            ));
                        }
                        let message = text("message").unwrap_or_default().to_owned();
                        tally.finished(id.to_owned(), outcome.to_owned(), message);
                    }
                }
                Message::Stray { file, line } => tally.strays.push((file, line)),
                Message::Ended { file, code, stderr } => tally.ended(file, code, stderr),
            }
        }
        Ok(())
    };
    consume(&rx)?;
    for forwarder in forwarders {
        let _ = forwarder.join();
    }
    drop(js_cache_lock.take());
    if let Some(browsers) = &asks.browsers {
        browsers.close();
    }
    // The map comes down before anything else is written.
    let map_shown = live.take().map(crucible_ui::live::Live::close).is_some();

    let type_files = if php_side {
        run_type_tests(
            &options,
            &runner,
            &declared,
            &paths,
            &cache,
            &mut stream,
            &mut readers,
            &mut history,
            &mut tally,
        )?
    } else {
        0
    };
    let duration = started.elapsed().as_secs_f64();
    let counts: Map<String, Value> = tally
        .counts
        .iter()
        .map(|(k, v)| (k.clone(), Value::from(*v)))
        .collect();
    emit(
        &mut stream,
        "run:finish",
        vec![
            ("duration", Value::from(duration)),
            ("counts", Value::Object(counts)),
            ("complete", Value::from(tally.broken.is_empty())),
        ],
    )?;
    // The stream ends: each plugin's input closes and it is waited for, so a
    // progress view is done before the run says what it came to.
    drop(stream);

    readers.finish(duration);
    // What the tests came to, said and kept as the `tests` step's detail.
    let (mut code, tests_failed, said) = finish_test_summary(
        &options,
        &mut tally,
        &checked,
        checks_failed,
        files.len() + js_files.len() + type_files,
        duration,
        flaky_seen,
    )?;
    if map_shown {
        // What the map leaves: the passed tree, then the problems and counts,
        // then the verdict, last so it is what is on screen.
        let color = crucible_ui::capabilities::Capabilities::detect().color;
        let finished: Vec<_> = finished_tests
            .iter()
            .map(|(id, outcome, duration)| crucible_ui::report::Finished {
                id,
                outcome,
                duration: *duration,
            })
            .collect();
        let mut tree = crucible_ui::report::passed_tree(&finished, color).join("\n");
        if !tree.is_empty() {
            tree.push_str("\n\n");
        }
        human
            .write_all(tree.as_bytes())
            .map_err(|e| e.to_string())?;
        human.write_all(&said).map_err(|e| e.to_string())?;
        let (verdict, style) = crucible_ui::report::verdict(
            &tally.counts,
            tally.broken.len(),
            usize::from(checks_failed),
        );
        let mut line = crucible_ui::screen::Screen::new(verdict.chars().count(), 1);
        line.put(0, 0, verdict, style);
        writeln!(human, "{}", line.render_row(0, color)).map_err(|e| e.to_string())?;
    } else {
        human.write_all(&said).map_err(|e| e.to_string())?;
    }
    if options.profile && !finished_tests.is_empty() {
        let mut slowest: Vec<_> = finished_tests.iter().collect();
        slowest.sort_by(|left, right| right.2.total_cmp(&left.2));
        writeln!(human, "Slowest tests:").map_err(|e| e.to_string())?;
        for (id, _, duration) in slowest.into_iter().take(10) {
            writeln!(human, "  {duration:.3}s {id}").map_err(|e| e.to_string())?;
        }
    }
    steps.push(run_report::step(
        "tests",
        !tests_failed,
        &String::from_utf8_lossy(&said),
        duration,
    ));

    if options.coverage {
        let (met, said) = run_coverage_step(&options, &declared, &cache, &files, &js_files)?;
        if !met {
            code = 1;
        }
        human.write_all(&said).map_err(|e| e.to_string())?;
        steps.push(run_report::step(
            "coverage",
            met,
            &String::from_utf8_lossy(&said),
            0.0,
        ));
    }

    if options.observe {
        let dir = cache.join("observe.tmp");
        let merged = observe::Merged::read(&dir, &files)?;
        merged.write(&cache)?;
        cache::index(&cache)?;
        let mut said = Vec::new();
        let held = merged.report(&mut said).map_err(|e| e.to_string())?;
        if !held {
            code = 1;
        }
        human.write_all(&said).map_err(|e| e.to_string())?;
        steps.push(run_report::step(
            "types",
            held,
            &String::from_utf8_lossy(&said),
            0.0,
        ));
        let _ = fs::remove_dir_all(&dir);
    }
    if let Err(why) = order::save(&cache, &history) {
        say(
            &mut human,
            &format!("crucible: the history was not saved: {why}"),
        )?;
    }
    human.flush().map_err(|e| e.to_string())?;
    write_report(&options, &declared, steps)?;
    let _ = fs::remove_dir_all(&memo_dir);
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The long options a text names, each `--name` up to a space, `[`, `=` or `]`.
    fn longs(text: &str) -> std::collections::BTreeSet<String> {
        text.split("--")
            .skip(1)
            .filter_map(|rest| {
                let name: String = rest
                    .chars()
                    .take_while(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '-')
                    .collect();
                (!name.is_empty()).then_some(name)
            })
            .collect()
    }

    #[test]
    fn new_php_cli_flags_parse() {
        let options = parse(
            [
                "--shard",
                "1/2",
                "--exclude-filter",
                "slow",
                "--parallel",
                "3",
                "--dirty",
                "--update-snapshots",
                "--phpstan-init",
                "--repeat",
                "3",
                "--retries",
                "2",
                "--stop-on-failure",
            ]
            .into_iter()
            .map(str::to_owned),
        )
        .expect("flags parse");
        assert_eq!(Some((0, 2)), options.shard);
        assert_eq!(vec!["slow".to_owned()], options.exclude_filter);
        assert_eq!(3, options.jobs);
        assert_eq!(Some("HEAD".to_owned()), options.changed);
        assert!(options.update_snapshots);
        assert!(options.phpstan_init);
        assert_eq!(3, options.repeat);
        assert_eq!(2, options.retries);
        assert!(options.stop_on_failure);
        assert!(parse(["--shard", "3/2"].into_iter().map(str::to_owned)).is_err());
        assert!(parse(["--repeat", "0"].into_iter().map(str::to_owned)).is_err());
        assert!(parse(["--retries", "-1"].into_iter().map(str::to_owned)).is_err());
    }

    #[test]
    fn last_failed_and_failure_policy_flags_parse() {
        let options = parse(
            [
                "--last-failed",
                "--fail-on-skipped",
                "--fail-on-flaky",
                "--fail-on-all-issues",
                "--no-fail-on-empty-test-suite",
                "--profile",
            ]
            .into_iter()
            .map(str::to_owned),
        )
        .expect("flags parse");
        assert!(options.last_failed);
        assert!(options.fail_on_skipped);
        assert!(options.fail_on_flaky);
        assert!(options.fail_on_all_issues);
        assert!(options.no_fail_on_empty);
        assert!(options.profile);
    }

    #[test]
    fn worker_budget_is_split_between_php_and_js_sides() {
        assert_eq!((0, 0), split_jobs(4, 0, 0));
        assert_eq!((4, 0), split_jobs(4, 10, 0));
        assert_eq!((2, 0), split_jobs(8, 2, 0));
        assert_eq!((0, 3), split_jobs(8, 0, 3));
        assert_eq!((2, 2), split_jobs(4, 10, 10));
        assert_eq!((3, 1), split_jobs(4, 9, 1));
        assert_eq!((1, 1), split_jobs(1, 1, 1));
    }

    #[test]
    fn config_and_no_config_are_opposites() {
        let options = parse(["--no-config".to_owned()].into_iter()).expect("no config");
        assert!(options.no_config);

        let options =
            parse(["--config".to_owned(), "ci.md".to_owned()].into_iter()).expect("config");
        assert_eq!(Some(PathBuf::from("ci.md")), options.config);

        assert!(
            parse(
                [
                    "--no-config".to_owned(),
                    "--config".to_owned(),
                    "ci.md".to_owned()
                ]
                .into_iter()
            )
            .is_err()
        );
    }

    #[test]
    fn help_documents_every_php_option_and_only_options_that_parse() {
        // HELP.md's PHP options table against the parser and the usage line,
        // as D-058 holds the Rust side's table to its parser (D-079).
        let help = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../HELP.md"))
            .expect("HELP.md");
        let table = help
            .split("\n## PHP options\n")
            .nth(1)
            .and_then(|rest| rest.split("\n## ").next())
            .expect("a PHP options table");
        let documented: std::collections::BTreeSet<String> = table
            .lines()
            .filter_map(|line| line.strip_prefix("| `--"))
            .filter_map(|row| row.split([' ', '[', '=', '`']).next())
            .map(str::to_owned)
            .collect();

        let mut usage = longs(USAGE);
        usage.insert("help".to_owned());
        assert_eq!(
            usage, documented,
            "HELP.md's PHP options and the usage line differ"
        );

        for long in &documented {
            let flag = format!("--{long}");
            let value = match long.as_str() {
                "root" => ".",
                "jobs" | "random-order-seed" => "1",
                "format" => "json",
                "report" => "junit=junit.xml",
                "order-by" => "random",
                _ => "x",
            };
            let mut line = vec![flag.clone(), value.to_owned()];
            if long == "random-order-seed" {
                line.extend(["--order-by".to_owned(), "random".to_owned()]);
            }
            if let Err(why) = parse(line.into_iter()) {
                assert!(
                    !why.starts_with("no option"),
                    "HELP.md documents {flag}, which does not parse: {why}"
                );
            }
        }
    }
}
