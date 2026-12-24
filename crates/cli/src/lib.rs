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

mod browser;
mod browser_cdp;
mod cache;
mod checks;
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
use declared::Declared;
use watch::Watch;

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
                     [--no-cache] [--explain-cache] [--lock-timeout SECONDS] [--capabilities] [PATH ...]";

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
    /// Say, on stderr, why each file's result was or was not cached.
    explain_cache: bool,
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
        let before = tree_stamp(&root);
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
            if tree_stamp(&root) != before {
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

fn root_from_args(args: &[String]) -> PathBuf {
    args.iter()
        .position(|arg| arg == "--root")
        .and_then(|at| args.get(at + 1))
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_default())
}

fn tree_stamp(root: &Path) -> Option<u64> {
    fn walk(dir: &Path, hash: &mut u64) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if matches!(
                name.as_ref(),
                ".git" | ".crucible.cache" | "target" | "vendor" | "node_modules"
            ) {
                continue;
            }
            let path = entry.path();
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let stamp = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos() as u64);
            for byte in path
                .to_string_lossy()
                .bytes()
                .chain(name.bytes())
                .chain(stamp.to_le_bytes())
            {
                *hash ^= u64::from(byte);
                *hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
            if meta.is_dir() {
                walk(&path, hash);
            }
        }
    }
    if !root.is_dir() {
        return None;
    }
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    walk(root, &mut hash);
    Some(hash)
}

fn has_js_tests(root: &Path) -> bool {
    fn walk(dir: &Path) -> bool {
        let Ok(entries) = fs::read_dir(dir) else {
            return false;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if matches!(
                name.as_str(),
                "node_modules" | "vendor" | "target" | ".git" | ".crucible.cache"
            ) {
                continue;
            }
            let path = entry.path();
            if path.is_dir() {
                if walk(&path) {
                    return true;
                }
            } else if name.ends_with(".test.ts")
                || name.ends_with(".test.tsx")
                || name.ends_with(".test.js")
                || name.ends_with(".test.mjs")
                || name.ends_with(".spec.ts")
                || name.ends_with(".spec.js")
                || name.ends_with(".spec.mjs")
            {
                return true;
            }
        }
        false
    }
    walk(root)
}

fn print_config(args: &[String]) -> ExitCode {
    let root = root_from_args(args);
    let explicit = args
        .windows(2)
        .find(|pair| pair[0] == "--config")
        .and_then(|pair| pair.get(1))
        .map(PathBuf::from);
    let declared = if args.iter().any(|arg| arg == "--no-config") {
        Ok(Declared::default())
    } else {
        Declared::read_config(&root, explicit.as_deref())
    };
    match declared {
        Ok(declared) => {
            let document = run_config::document(&declared);
            match serde_json::to_string_pretty(&document) {
                Ok(text) => {
                    println!("{text}");
                    ExitCode::SUCCESS
                }
                Err(why) => {
                    eprintln!("crucible: config: {why}");
                    ExitCode::from(2)
                }
            }
        }
        Err(why) => {
            eprintln!("crucible: config: {why}");
            ExitCode::from(2)
        }
    }
}

fn print_schema(args: &[String]) -> ExitCode {
    let mut kind = "config";
    let mut at = 2;
    while at < args.len() {
        match args[at].as_str() {
            "--root" | "--config" => at += 2,
            arg if arg.starts_with('-') => at += 1,
            arg => {
                kind = arg;
                at += 1;
            }
        }
    }
    let text = match kind {
        "config" => crucible_rules::schema::CONFIG_SCHEMA,
        "frontmatter" => crucible_rules::schema::FRONTMATTER_SCHEMA,
        other => {
            eprintln!("crucible: schema: unknown schema `{other}`; known: config, frontmatter");
            return ExitCode::from(2);
        }
    };
    print!("{text}");
    if !text.ends_with('\n') {
        println!();
    }
    ExitCode::SUCCESS
}

fn migrate_config(args: &[String]) -> ExitCode {
    let root = root_from_args(args);
    let source = ["phpunit.xml", "phpunit.xml.dist"]
        .iter()
        .map(|name| root.join(name))
        .find(|path| path.is_file());
    let Some(source) = source else {
        eprintln!(
            "migrate-config: no phpunit.xml or phpunit.xml.dist under {}",
            root.display()
        );
        return ExitCode::from(2);
    };
    let Ok(xml) = fs::read_to_string(&source) else {
        return ExitCode::from(2);
    };
    let mut fields = serde_json::Map::new();
    let mut php = serde_json::Map::new();
    if let Some(at) = xml.find("bootstrap=\"") {
        let rest = &xml[at + "bootstrap=\"".len()..];
        if let Some(end) = rest.find('"') {
            php.insert("bootstrap".to_owned(), Value::from(&rest[..end]));
        }
    }
    let mut directories = Vec::new();
    let mut rest = xml.as_str();
    while let Some(at) = rest.find("<directory") {
        rest = &rest[at + "<directory".len()..];
        if let Some(start) = rest.find('>') {
            let after = &rest[start + 1..];
            if let Some(end) = after.find("</directory>") {
                let path = after[..end].trim();
                if !path.is_empty() && !directories.contains(&path.to_owned()) {
                    directories.push(path.to_owned());
                }
            }
        }
    }
    if !directories.is_empty() {
        fields.insert("tests".to_owned(), Value::from(directories));
    }
    if root.join("composer.json").is_file() {
        php.insert("declare".to_owned(), serde_json::json!(["phpunit"]));
    }
    let mut source_dirs = Vec::new();
    for folder in ["app", "src"] {
        if root.join(folder).is_dir() {
            source_dirs.push(folder);
        }
    }
    if !source_dirs.is_empty() {
        php.insert("source".to_owned(), serde_json::json!(source_dirs));
    }
    if !php.is_empty() {
        fields.insert("php".to_owned(), Value::Object(php));
    }
    let vc_test = root.join("scripts/vc-test/cli.mjs");
    let has_js_tests = has_js_tests(&root);
    let js_declared = if vc_test.is_file() {
        fields.insert(
            "js".to_owned(),
            serde_json::json!({
                "runner": "vc-test",
                "runners": {
                    "vc-test": {"script": "scripts/vc-test/cli.mjs"}
                }
            }),
        );
        true
    } else if [
        "vite.config.ts",
        "vite.config.js",
        "vite.config.mjs",
        "vitest.config.ts",
        "vitest.config.js",
    ]
    .iter()
    .any(|name| root.join(name).is_file())
        || has_js_tests
    {
        fields.insert("js".to_owned(), serde_json::json!({}));
        true
    } else {
        false
    };
    if has_js_tests && js_declared {
        fields.insert(
            "scan".to_owned(),
            serde_json::json!({"js": ["**/*.test.*", "**/*.spec.*"]}),
        );
    }
    let path = root.join("crucible.toml");
    if path.exists() {
        eprintln!("migrate-config: {} already exists", path.display());
        return ExitCode::from(2);
    }
    let body = match toml::to_string(&Value::Object(fields)) {
        Ok(body) => body,
        Err(why) => {
            eprintln!("migrate-config: {why}");
            return ExitCode::from(2);
        }
    };
    match fs::write(&path, body) {
        Ok(()) => {
            println!("migrate-config: wrote {}", path.display());
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("migrate-config: {why}");
            ExitCode::from(2)
        }
    }
}

fn coverage_by_line(
    root: &Path,
) -> Result<BTreeMap<String, BTreeMap<u64, BTreeSet<String>>>, String> {
    let path = root.join(".crucible.cache/coverage-lines.json");
    let text = fs::read_to_string(&path)
        .map_err(|_| "no coverage-lines.json; run with --coverage first".to_owned())?;
    let value = serde_json::from_str::<Value>(&text)
        .map_err(|_| "coverage-lines.json is not JSON".to_owned())?;
    let mut by_file: BTreeMap<String, BTreeMap<u64, BTreeSet<String>>> = BTreeMap::new();
    for (id, files) in value
        .get("tests")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|m| m.iter())
    {
        for (file, lines) in files.as_object().into_iter().flat_map(|m| m.iter()) {
            for line in lines
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_u64)
            {
                by_file
                    .entry(file.clone())
                    .or_default()
                    .entry(line)
                    .or_default()
                    .insert(id.clone());
            }
        }
    }
    Ok(by_file)
}

fn mutate(args: &[String]) -> ExitCode {
    struct Restore {
        path: PathBuf,
        text: String,
    }
    impl Drop for Restore {
        fn drop(&mut self) {
            let _ = fs::write(&self.path, &self.text);
        }
    }
    let root = root_from_args(args);
    let mut target: Option<(String, u64)> = None;
    let mut require_detected = false;
    let mut json_path: Option<PathBuf> = None;
    let mut at = 2;
    while at < args.len() {
        let arg = &args[at];
        if arg == "--require-detected" {
            require_detected = true;
        } else if let Some(path) = arg.strip_prefix("--json=") {
            json_path = Some(PathBuf::from(path));
        } else if arg == "--json" {
            if let Some(path) = args.get(at + 1) {
                json_path = Some(PathBuf::from(path));
                at += 1;
            }
        } else if matches!(arg.as_str(), "--root" | "--format" | "--jobs") {
            at += 1;
        } else if arg == "mutate" || arg.starts_with("--") {
            // the subcommand and other flags
        } else if let Some((file, line)) = arg.rsplit_once(':')
            && let Ok(line) = line.parse::<u64>()
        {
            target = Some((file.replace('\\', "/"), line));
        }
        at += 1;
    }
    let by_file = match coverage_by_line(&root) {
        Ok(by_file) => by_file,
        Err(why) => {
            eprintln!("mutate: {why}");
            return ExitCode::from(2);
        }
    };
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("cargo-crucible"));
    let mut killed = 0usize;
    let mut survived = 0usize;
    let mut restored = 0usize;
    let mut restored_ok = 0usize;
    let mut proved: Vec<Value> = Vec::new();
    let pairs = [("===", "!=="), ("!==", "==="), ("==", "!="), ("!=", "==")];
    for (file, lines) in by_file {
        if let Some((wanted, _)) = &target
            && wanted != &file
        {
            continue;
        }
        let path = root.join(&file);
        let Ok(original) = fs::read_to_string(&path) else {
            continue;
        };
        let source_lines: Vec<&str> = original.lines().collect();
        for (line, tests) in lines {
            if let Some((_, wanted)) = &target
                && *wanted != line
            {
                continue;
            }
            let Some(source) = source_lines.get((line as usize).saturating_sub(1)) else {
                continue;
            };
            let Some((from, to)) = pairs.iter().find(|(from, _)| source.contains(from)) else {
                continue;
            };
            let mut mutated = String::new();
            for (index, part) in original.split_inclusive('\n').enumerate() {
                if index as u64 + 1 == line {
                    mutated.push_str(&part.replacen(from, to, 1));
                } else {
                    mutated.push_str(part);
                }
            }
            let guard = Restore {
                path: path.clone(),
                text: original.clone(),
            };
            if fs::write(&path, &mutated).is_err() {
                continue;
            }
            let mut command = std::process::Command::new(&exe);
            command
                .arg("--root")
                .arg(&root)
                .arg("--jobs")
                .arg("1")
                .arg("--format")
                .arg("agent");
            for id in &tests {
                command.arg("--run-test-id").arg(id);
            }
            let output = command.output();
            let is_killed = match output {
                Ok(output) => !output.status.success(),
                Err(_) => false,
            };
            drop(guard);
            restored += 1;
            if fs::read_to_string(&path).is_ok_and(|text| text == original) {
                restored_ok += 1;
            }
            if is_killed {
                killed += 1;
                println!("MUTANT {file}:{line} {from} -> {to} killed");
                proved.push(serde_json::json!({"file": file, "line": line, "from": from, "to": to, "status": "killed"}));
            } else {
                survived += 1;
                println!("MUTANT {file}:{line} {from} -> {to} SURVIVED");
                proved.push(serde_json::json!({"file": file, "line": line, "from": from, "to": to, "status": "survived"}));
            }
        }
    }
    let total = killed + survived;
    let restoration = if restored == restored_ok {
        "verified"
    } else {
        "failed"
    };
    println!("mutations: {killed}/{total} killed; source restoration {restoration}");
    if let Some(path) = json_path {
        let report = serde_json::json!({
            "kind": "mutation-proof",
            "mutants": proved,
            "summary": {"total": total, "killed": killed, "survived": survived},
            "restoration": restoration,
            "successful": survived == 0 && restored == restored_ok,
        });
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Err(why) = fs::write(
            &path,
            serde_json::to_string_pretty(&report).unwrap_or_default(),
        ) {
            eprintln!("mutate: {}: {why}", path.display());
            return ExitCode::from(2);
        }
    }
    if total == 0 {
        eprintln!("mutate: no mutable lines with coverage were found");
        return ExitCode::from(2);
    }
    if require_detected && survived > 0 {
        eprintln!("mutate: detection requirement NOT SATISFIED ({survived} survived)");
        return ExitCode::from(1);
    }
    if survived == 0 && restored == restored_ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn mutation_index(args: &[String]) -> ExitCode {
    let root = root_from_args(args);
    let by_file = match coverage_by_line(&root) {
        Ok(by_file) => by_file,
        Err(why) => {
            eprintln!("mutation-index: {why}");
            return ExitCode::from(2);
        }
    };
    let mut index: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (file, lines) in by_file {
        for (line, ids) in lines {
            index
                .entry(format!("{file}:{line}"))
                .or_default()
                .extend(ids);
        }
    }
    let out = Value::Object(
        index
            .into_iter()
            .map(|(key, tests)| {
                (
                    key,
                    Value::Array(tests.into_iter().map(Value::from).collect()),
                )
            })
            .collect(),
    );
    if let Some(at) = args
        .iter()
        .position(|arg| arg == "--out")
        .and_then(|at| args.get(at + 1))
    {
        if let Err(why) = fs::write(at, serde_json::to_string_pretty(&out).unwrap_or_default()) {
            eprintln!("mutation-index: {why}");
            return ExitCode::from(2);
        }
    } else {
        println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
    }
    ExitCode::SUCCESS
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
        for path in &configured_paths {
            js::collect(&options.root, path, &mut js_files, &declared.scan.js);
        }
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
        let config =
            "includes:\n    - .crucible.cache/phpstan-runner/phpstan/extension.neon\n".to_owned();
        fs::write(options.root.join("phpstan-crucible.neon"), config)
            .map_err(|e| format!("phpstan-init: {e}"))?;
        say(
            &mut human,
            "crucible: wrote phpstan-crucible.neon; include it in phpstan.neon and run PHPStan with --autoload-file=.crucible.cache/phpstan-runner/phpstan/autoload.php",
        )?;
        return Ok(0);
    }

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
            &declared,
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
            let mut stream = Writer::new(file);
            let emit = |writer: &mut Writer<File>, name: &str, payload: Vec<(&str, Value)>| {
                writer
                    .emit(name, payload)
                    .map(drop)
                    .map_err(|e| format!("the event stream: {e}"))
            };
            emit(&mut stream, "run:start", run_start_payload(0, 0, &declared))?;
            for check in &checked {
                emit(&mut stream, "check:finish", check_payload(check))?;
            }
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
            let report = run_report::report(steps);
            run_report::write(
                &options.report,
                &report,
                &options.root,
                &declared.plugins,
                &mut io::stdout(),
            )?;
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
                let report = run_report::report(steps);
                run_report::write(
                    &options.report,
                    &report,
                    &options.root,
                    &declared.plugins,
                    &mut io::stdout(),
                )?;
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
    // the project's frontend assets.
    // A filter or a line narrows what runs, so it is part of an entry's key
    // (the stored run keeps its left-out count).
    let php_cache_enabled = !options.no_cache
        && !options.update_snapshots
        && options.shard.is_none()
        && !options.stop_on_failure
        && options.repeat == 1
        && options.retries == 0
        && !options.coverage
        && !options.observe
        && !options.watch
        && options.run_ids.is_empty()
        && options.test_files_file.is_none()
        && options.order.by.is_none();
    let variation = format!(
        "{}\0{}\0{}\0{}",
        selection_json.as_deref().unwrap_or(""),
        options.filter.as_deref().unwrap_or(""),
        options.exclude_filter.join("\u{1f}"),
        options.line.map_or(String::new(), |line| line.to_string()),
    );
    if options.explain_cache && !php_cache_enabled {
        let mut why = Vec::new();
        for (on, name) in [
            (options.no_cache, "--no-cache"),
            (options.update_snapshots, "--update-snapshots"),
            (options.shard.is_some(), "--shard"),
            (options.stop_on_failure, "--stop-on-failure"),
            (options.repeat != 1, "--repeat"),
            (options.retries != 0, "--retries"),
            (options.coverage, "--coverage"),
            (options.observe, "--observe-types"),
            (options.watch, "--watch"),
            (!options.run_ids.is_empty(), "test ids"),
            (options.test_files_file.is_some(), "a test-files list"),
            (options.order.by.is_some(), "--order-by"),
        ] {
            if on {
                why.push(name);
            }
        }
        eprintln!("crucible: cache: off for this run: {}", why.join(", "));
    }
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
        &variation,
        php_cache_enabled,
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
    let js_cache_enabled = php_cache_enabled && !js_files.is_empty();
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
            &variation,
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
    emit(
        &mut stream,
        "run:start",
        run_start_payload(files.len() + js_files.len(), jobs, &declared),
    )?;
    for check in &checked {
        emit(&mut stream, "check:finish", check_payload(check))?;
    }

    // Largest first, which keeps the workers even, unless an order is asked for.
    let size = |file: &String| fs::metadata(options.root.join(file)).map_or(0, |m| m.len());
    let mut queued = files.clone();
    queued.sort_by_key(|file| std::cmp::Reverse(size(file)));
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
                        exclude_filter: &options.exclude_filter,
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
                        explain_cache: options.explain_cache,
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
            if options.explain_cache {
                eprintln!("crucible: cache: {file}: reused, its inputs are unchanged");
            }
            let left_out = js_cache.as_ref().map_or(0, |cache| cache.left_out(&file));
            emit_cached(&tx, &file, tests, left_out, options.lock_timeout);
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
                    emit(&mut stream, &frame.event, frame.payload.clone())?;
                    let text = |field: &str| frame.payload.get(field).and_then(Value::as_str);
                    if frame.event == "test:start"
                        && let Some(live) = live.as_mut()
                    {
                        live.started(text("id").unwrap_or_default());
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
                        finished_tests.push((
                            id.to_owned(),
                            outcome.to_owned(),
                            duration.unwrap_or(0.0),
                        ));
                    }
                    tally.event(frame);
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

    let mut type_files = 0usize;
    if options.only.is_empty() || options.only.iter().any(|s| s == "php") {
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
            &runner,
            &options.php,
            &options.root,
            &type_paths,
            phpstan.map(|(configuration, _)| configuration),
            phpstan.and_then(|(_, memory_limit)| memory_limit),
        );
        if counted > 0 || !results.is_empty() {
            type_files = counted;
            let mut type_counts: BTreeMap<&str, u64> = BTreeMap::new();
            emit(&mut stream, "suite:start", [("file", Value::from("types"))])?;
            for result in results {
                emit(
                    &mut stream,
                    "test:start",
                    [("id", Value::from(result.id.clone()))],
                )?;
                emit(
                    &mut stream,
                    "test:finish",
                    [
                        ("id", Value::from(result.id.clone())),
                        ("outcome", Value::from(result.outcome)),
                        ("duration", Value::from(0.0)),
                        (
                            "message",
                            Value::from(if result.message.is_empty() {
                                String::new()
                            } else {
                                result.message.clone()
                            }),
                        ),
                    ],
                )?;
                readers.test(&result.id, result.outcome);
                history.record(&result.id, result.outcome, Some(0.0), false);
                *type_counts.entry(result.outcome).or_default() += 1;
                tally.finished(result.id, result.outcome.to_owned(), result.message);
            }
            let counts: Map<String, Value> = type_counts
                .into_iter()
                .map(|(k, v)| (k.to_owned(), Value::from(v)))
                .collect();
            emit_suite_finish(&mut stream, "types", counts, 0)?;
        }
    }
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
    let mut said = Vec::new();
    tally
        .report(
            &mut said,
            files.len() + js_files.len() + type_files,
            duration,
        )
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
        let mut slowest = finished_tests.clone();
        slowest.sort_by(|left, right| right.2.total_cmp(&left.2));
        writeln!(human, "Slowest tests:").map_err(|e| e.to_string())?;
        for (id, _, duration) in slowest.iter().take(10) {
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
        let dir = cache.join("coverage.tmp");
        let mut said = Vec::new();
        js::coverage_artifacts(&dir, &options.root, &js_files, &declared.source)?;
        let covered: Vec<String> = files.iter().chain(&js_files).cloned().collect();
        let met = match coverage::Merged::read(&dir, &covered) {
            Ok(merged) => {
                merged.write(&cache, &options.root)?;
                merged
                    .write_reports(&options.coverage_outputs, &options.root)
                    .map_err(|e| e.to_string())?;
                cache::index(&cache)?;
                let mut met = merged
                    .report(&mut said, &options.root, &declared)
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
        let _ = fs::remove_dir_all(&dir);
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
    if options.report.any() {
        let report = run_report::report(steps);
        run_report::write(
            &options.report,
            &report,
            &options.root,
            &declared.plugins,
            &mut io::stdout(),
        )?;
    }
    let _ = fs::remove_dir_all(&memo_dir);
    Ok(code)
}

/// The tests the files to run held in the history, when every one of them
/// is there; none when a file is new to it, so the map's total grows.
fn expected_tests<'a>(
    history: &crucible_rules::history::History,
    files: impl Iterator<Item = &'a String>,
) -> Option<usize> {
    let mut per_file: BTreeMap<&str, usize> = BTreeMap::new();
    for id in history.tests.keys() {
        if let Some((file, _)) = id.split_once("::") {
            *per_file.entry(file).or_default() += 1;
        }
    }
    let mut total = 0;
    for file in files {
        total += per_file.get(file.as_str()).copied()?;
    }
    (total > 0).then_some(total)
}

fn copy_dir(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// Splits the run's worker budget between PHP and JavaScript files in
/// proportion to their counts. A side with work gets at least one worker, so
/// both sides run together; `--jobs 1` with both sides therefore starts two
/// workers, one per side, and never more than one per selected file.
fn split_jobs(jobs: usize, php: usize, js: usize) -> (usize, usize) {
    let total = php + js;
    if total == 0 {
        return (0, 0);
    }
    if js == 0 {
        return (jobs.min(php).max(1), 0);
    }
    if php == 0 {
        return (0, jobs.min(js).max(1));
    }
    let workers = jobs.min(total).max(2);
    let php_jobs = ((workers * php + total / 2) / total).clamp(1, workers - 1);
    (php_jobs, workers - php_jobs)
}

/// The map's title: crucible's release and the sides the run runs.
fn brand(php: &[String], js: &[String]) -> String {
    let release: Vec<&str> = env!("CARGO_PKG_VERSION").split('.').take(2).collect();
    let sides = match (php.is_empty(), js.is_empty()) {
        (false, false) => "PHP + JavaScript",
        (true, false) => "JavaScript",
        _ => "PHP",
    };
    format!("crucible v{} · {sides}", release.join("."))
}

/// Starts `jobs` workers on `files`, in their order, and returns what they
/// say. The channel closes when the last worker ends.
#[allow(clippy::too_many_arguments)]
fn start(
    options: &Options,
    runner: &Runner,
    bootstrap: Option<PathBuf>,
    declared: &Arc<Declared>,
    asks: &Arc<Asks>,
    files: Vec<String>,
    jobs: usize,
    cache_dir: PathBuf,
    result_cache: Arc<result_cache::ResultCache>,
) -> mpsc::Receiver<Message> {
    let queue = Arc::new(Mutex::new(VecDeque::from(files)));
    let gate = Arc::new(Gate::default());
    let (tx, rx) = mpsc::channel();

    for _ in 0..jobs {
        let queue = Arc::clone(&queue);
        let gate = Arc::clone(&gate);
        let tx = tx.clone();
        let runner = runner.clone();
        let php = options.php.clone();
        let root = options.root.clone();
        let exclude_filter = options.exclude_filter.clone();
        let line = options.line;
        let lock_timeout = options.lock_timeout;
        let explain_cache = options.explain_cache;
        let cache_dir = cache_dir.clone();
        let result_cache = Arc::clone(&result_cache);
        let update_snapshots = options.update_snapshots;
        let bootstrap = bootstrap.clone();
        let declared = Arc::clone(declared);
        let asks = Arc::clone(asks);
        thread::spawn(move || {
            let (names, source, ini) = declared_lists(&declared);
            let driver: Vec<(&str, &str)> = asks
                .driver
                .iter()
                .map(|(name, value)| (name.as_str(), value.as_str()))
                .collect();
            let worker = Worker {
                runner: &runner,
                php: &php,
                root: &root,
                bootstrap: bootstrap.as_deref(),
                declarations: Declarations {
                    names: &names,
                    source: &source,
                    ini: &ini,
                    browser: declared.browser.as_deref(),
                },
                filter: asks.filter.as_deref(),
                exclude_filter: &exclude_filter,
                update_snapshots,
                coverage: asks.coverage.as_deref(),
                observe: asks.observe.as_deref(),
                driver: &driver,
                gate: &gate,
                browsers: asks.browsers.as_ref(),
                memo: asks.memo.as_path(),
                selection: asks.selection.as_deref(),
                repeat: asks.repeat,
                retries: asks.retries,
                stop_on_failure: asks.stop_on_failure,
                shard: asks.shard,
                line,
                cache_dir: &cache_dir,
                result_cache: &result_cache,
                lock_timeout,
                explain_cache,
            };
            loop {
                let Some(file) = queue
                    .lock()
                    .expect("no worker panics holding the queue")
                    .pop_front()
                else {
                    break;
                };
                gate.enter();
                let alone = run_file(&worker, file, &tx);
                gate.leave(alone);
            }
        });
    }
    rx
}

/// Which files run at once. Every file enters before its `php` starts and
/// leaves when it ends. A file that calls `alone()` stops at the gate after it
/// loads: it waits until no other file runs, and while it waits or runs no
/// file enters, so one waiting is never starved by files that keep starting.
#[derive(Default)]
struct Gate {
    state: Mutex<GateState>,
    changed: Condvar,
}

#[derive(Default)]
struct GateState {
    /// Files started and not waiting to run alone, the one running alone too.
    running: usize,
    /// Files waiting to run alone.
    waiting: usize,
    /// Whether a file is running alone.
    alone: bool,
}

impl Gate {
    fn lock(&self) -> std::sync::MutexGuard<'_, GateState> {
        self.state
            .lock()
            .expect("no worker panics holding the gate")
    }

    fn enter(&self) {
        let state = self.lock();
        let mut state = self
            .changed
            .wait_while(state, |s| s.alone || s.waiting > 0)
            .expect("no worker panics holding the gate");
        state.running += 1;
    }

    /// Returns once the calling file, already entered, runs alone.
    fn wait_alone(&self) {
        let mut state = self.lock();
        state.running -= 1;
        state.waiting += 1;
        self.changed.notify_all();
        let mut state = self
            .changed
            .wait_while(state, |s| s.alone || s.running > 0)
            .expect("no worker panics holding the gate");
        state.waiting -= 1;
        state.alone = true;
        state.running += 1;
    }

    fn leave(&self, alone: bool) {
        let mut state = self.lock();
        state.running -= 1;
        if alone {
            state.alone = false;
        }
        self.changed.notify_all();
    }
}

/// What every file a worker runs shares.
struct Worker<'a> {
    runner: &'a Runner,
    php: &'a str,
    root: &'a Path,
    bootstrap: Option<&'a Path>,
    declarations: Declarations<'a>,
    filter: Option<&'a str>,
    exclude_filter: &'a [String],
    update_snapshots: bool,
    coverage: Option<&'a Path>,
    observe: Option<&'a Path>,
    driver: &'a [(&'a str, &'a str)],
    gate: &'a Gate,
    /// The run's browser, when it declares one.
    browsers: Option<&'a Arc<browser::Browsers>>,
    /// The run's shared memo folder.
    memo: &'a Path,
    /// Selection criteria JSON.
    selection: Option<&'a str>,
    repeat: usize,
    retries: usize,
    stop_on_failure: bool,
    shard: Option<(usize, usize)>,
    /// Run only the test at or above this Markdown line.
    line: Option<u64>,
    cache_dir: &'a Path,
    result_cache: &'a result_cache::ResultCache,
    lock_timeout: Duration,
    explain_cache: bool,
}

/// Runs one file and sends its events as they come, then how it ended.
/// Returns whether the file ran alone.
fn run_file(worker: &Worker, file: String, tx: &mpsc::Sender<Message>) -> bool {
    let Worker {
        runner,
        php,
        root,
        bootstrap,
        declarations,
        filter,
        exclude_filter,
        update_snapshots,
        coverage,
        observe,
        driver,
        gate,
        browsers,
        memo,
        selection,
        repeat,
        retries,
        stop_on_failure,
        shard,
        line,
        cache_dir,
        result_cache,
        lock_timeout,
        explain_cache,
    } = worker;
    let mut _lock = None;
    match lock::acquire(cache_dir, &format!("file:{file}"), Some(*lock_timeout)) {
        Ok(Some(held)) => _lock = Some(held),
        Ok(None) => {
            let _ = tx.send(Message::Ended {
                file: file.clone(),
                code: Some(2),
                stderr: format!(
                    "locked: another Crucible run held {} for {} s",
                    file,
                    lock_timeout.as_secs_f64()
                ),
            });
            return false;
        }
        Err(error) => {
            let _ = tx.send(Message::Ended {
                file: file.clone(),
                code: Some(2),
                stderr: format!("lock: {error}"),
            });
            return false;
        }
    }
    let fingerprint = result_cache.fingerprint(&file);
    if let Some(fp) = fingerprint.as_deref()
        && let Some(tests) = result_cache.load_valid(&file, fp)
    {
        if *explain_cache {
            eprintln!("crucible: cache: {file}: reused, its inputs are unchanged");
        }
        emit_cached(
            tx,
            &file,
            tests,
            result_cache.left_out(&file),
            *lock_timeout,
        );
        return false;
    }
    let artifact = coverage.map(|dir| coverage::artifact(dir, &file));
    let observed = observe.map(|dir| coverage::artifact(dir, &file));
    let excluded: Vec<&str> = exclude_filter.iter().map(String::as_str).collect();
    let asked = Asked {
        filter: *filter,
        exclude: &excluded,
        coverage: artifact.as_deref(),
        observe: observed.as_deref(),
        memo: Some(memo),
        selection: *selection,
        repeat: *repeat,
        retries: *retries,
        stop_on_failure: *stop_on_failure,
        shard: *shard,
        list_only: false,
        line: *line,
        heading_group: None,
        ini: driver,
    };
    let mut command = runner.command(php, root, *bootstrap, declarations, &asked, &file);
    if *update_snapshots {
        command.env("CRUCIBLE_UPDATE_SNAPSHOTS", "1");
    }
    let spawned = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(e) => {
            let _ = tx.send(Message::Ended {
                file,
                code: None,
                stderr: format!("{php} did not start: {e}"),
            });
            return false;
        }
    };
    // The runner reads stdin only for the answers to what it asks (`answer`)
    // and, while it waits, its pages' requests (`browser`).
    let stdin = Arc::new(Mutex::new(child.stdin.take()));
    let session =
        browsers.map(|browsers| browser::Session::new(Arc::clone(browsers), Arc::clone(&stdin)));
    let mut alone = false;
    let mut watch = None;

    // stderr is drained on its own thread, so a runner filling that pipe
    // never stalls on it while its stdout is read here.
    let mut stderr_pipe = child.stderr.take().expect("stderr is piped");
    let stderr = thread::spawn(move || {
        let mut text = Vec::new();
        let _ = stderr_pipe.read_to_end(&mut text);
        String::from_utf8_lossy(&text).into_owned()
    });

    let stdout = BufReader::new(child.stdout.take().expect("stdout is piped"));
    let mut finished_for_cache: Vec<result_cache::CachedTest> = Vec::new();
    let mut left_out = 0;
    for line in stdout.split(b'\n') {
        let Ok(line) = line else { break };
        let line = String::from_utf8_lossy(&line).into_owned();
        let message = match Frame::parse(&line) {
            // The browser's traffic is the runner's and crucible's alone.
            Ok(frame) if frame.event.starts_with("browser:") => {
                match (&session, frame.event.as_str()) {
                    (Some(session), "browser:ask") => session.ask(frame.payload),
                    (Some(session), _) => session.respond(frame.payload),
                    (None, _) => say(&stdin, r#"{"error":"the run declares no browser"}"#),
                }
                continue;
            }
            Ok(frame) => {
                if frame.event == "suite:finish" {
                    left_out = frame
                        .payload
                        .get("left_out")
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                }
                if frame.event == "test:finish"
                    && let (Some(id), Some(outcome)) = (
                        frame.payload.get("id").and_then(Value::as_str),
                        frame.payload.get("outcome").and_then(Value::as_str),
                    )
                {
                    finished_for_cache.push(result_cache::CachedTest {
                        id: id.to_owned(),
                        outcome: outcome.to_owned(),
                        duration: frame
                            .payload
                            .get("duration")
                            .and_then(Value::as_f64)
                            .unwrap_or(0.0),
                    });
                }
                if let Some(said) = answer(&frame, gate, &mut alone, &mut watch) {
                    say(&stdin, &said);
                }
                Message::Event(frame)
            }
            Err(_) => Message::Stray {
                file: file.clone(),
                line,
            },
        };
        let _ = tx.send(message);
    }
    if let Some(session) = &session {
        session.close();
    }
    stdin
        .lock()
        .expect("no thread panics writing to the runner")
        .take();

    let code = child.wait().ok().and_then(|status| status.code());
    let stderr = stderr.join().unwrap_or_default();
    if *explain_cache {
        let reason = not_stored(
            fingerprint.as_deref(),
            code,
            &stderr,
            &finished_for_cache,
            fingerprint
                .as_deref()
                .is_some_and(|fp| result_cache.unchanged(&file, fp)),
        );
        eprintln!("crucible: cache: {file}: {}", reason.unwrap_or("stored"));
    }
    if let Some(fp) = fingerprint.as_deref()
        && code == Some(0)
        && stderr.trim().is_empty()
        && !finished_for_cache.is_empty()
        && finished_for_cache.iter().any(|test| test.outcome == "pass")
        && finished_for_cache
            .iter()
            .all(|test| matches!(test.outcome.as_str(), "pass" | "skip"))
        && result_cache.unchanged(&file, fp)
    {
        let _ = result_cache.save(&file, fp, finished_for_cache, left_out);
    }
    let _ = tx.send(Message::Ended { file, code, stderr });
    alone
}

/// Why a file's clean result was not stored, or None when it is.
fn not_stored(
    fingerprint: Option<&str>,
    code: Option<i32>,
    stderr: &str,
    finished: &[result_cache::CachedTest],
    unchanged: bool,
) -> Option<&'static str> {
    if fingerprint.is_none() {
        Some(
            "not cacheable (`crucible.cache: false`, an unreadable dependency, or no cache for this run)",
        )
    } else if code != Some(0) {
        Some("not stored: the runner did not end with 0")
    } else if !stderr.trim().is_empty() {
        Some("not stored: the runner wrote to stderr")
    } else if !finished.iter().any(|test| test.outcome == "pass") {
        Some("not stored: no test passed")
    } else if !finished
        .iter()
        .all(|test| matches!(test.outcome.as_str(), "pass" | "skip"))
    {
        Some("not stored: a test did not pass or skip")
    } else if !unchanged {
        Some("not stored: its inputs changed while it ran")
    } else {
        None
    }
}

/// Emit the events of a file whose cached result was reused.
fn emit_cached(
    tx: &mpsc::Sender<Message>,
    file: &str,
    tests: Vec<result_cache::CachedTest>,
    left_out: u64,
    _lock_timeout: Duration,
) {
    let frame = |event: &str, payload: Map<String, Value>| {
        Message::Event(Frame {
            ver: 1,
            event: event.to_owned(),
            ts: String::new(),
            seq: 0,
            payload,
        })
    };
    let mut start = Map::new();
    start.insert("file".to_owned(), Value::from(file));
    let _ = tx.send(frame("suite:start", start));
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    for test in tests {
        let outcome = if test.outcome == "pass" {
            "cached"
        } else {
            "skip"
        };
        let mut test_start = Map::new();
        test_start.insert("id".to_owned(), Value::from(test.id.clone()));
        let _ = tx.send(frame("test:start", test_start));
        let mut finish = Map::new();
        finish.insert("id".to_owned(), Value::from(test.id));
        finish.insert("outcome".to_owned(), Value::from(outcome));
        finish.insert("duration".to_owned(), Value::from(test.duration));
        finish.insert("cached".to_owned(), Value::from(true));
        let _ = tx.send(frame("test:finish", finish));
        *counts.entry(outcome.to_owned()).or_default() += 1;
    }
    let mut suite = Map::new();
    suite.insert("file".to_owned(), Value::from(file));
    suite.insert(
        "counts".to_owned(),
        Value::Object(
            counts
                .into_iter()
                .map(|(k, v)| (k, Value::from(v)))
                .collect(),
        ),
    );
    suite.insert("left_out".to_owned(), Value::from(left_out));
    let _ = tx.send(frame("suite:finish", suite));
    let _ = tx.send(Message::Ended {
        file: file.to_owned(),
        code: Some(0),
        stderr: String::new(),
    });
}

/// One line to the runner, when it still reads.
fn say(stdin: &Mutex<Option<std::process::ChildStdin>>, line: &str) {
    if let Some(to) = stdin
        .lock()
        .expect("no thread panics writing to the runner")
        .as_mut()
    {
        let _ = to
            .write_all(format!("{line}\n").as_bytes())
            .and_then(|()| to.flush());
    }
}

/// What crucible answers a runner that asks: `suite:alone` once no other file
/// runs; `test:watch` once the path is watched, or why not; `test:wait` once
/// the watched path changes or the seconds pass. Any other event asks nothing.
fn answer(
    frame: &Frame,
    gate: &Gate,
    alone: &mut bool,
    watch: &mut Option<Watch>,
) -> Option<String> {
    match frame.event.as_str() {
        "suite:alone" => {
            if !*alone {
                gate.wait_alone();
                *alone = true;
            }
            Some("go".to_owned())
        }
        "test:watch" => {
            let path = frame
                .payload
                .get("path")
                .and_then(Value::as_str)
                .unwrap_or_default();
            match Watch::new(Path::new(path)) {
                Ok(watching) => {
                    *watch = Some(watching);
                    Some("watching".to_owned())
                }
                Err(why) => {
                    *watch = None;
                    Some(format!("not watched: {why}"))
                }
            }
        }
        "test:wait" => {
            let seconds = frame
                .payload
                .get("seconds")
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
                .max(0.0);
            let woke = watch
                .as_mut()
                .map(|watching| watching.wait(Duration::from_secs_f64(seconds)));
            Some(match woke {
                Some(Ok(true)) => "changed".to_owned(),
                Some(Ok(false)) => "timeout".to_owned(),
                Some(Err(why)) => format!("not watched: {why}"),
                None => "not watched".to_owned(),
            })
        }
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn declared_lists(declared: &Declared) -> (Vec<&str>, Vec<&str>, Vec<(&str, &str)>) {
    let names = declared.declare.iter().map(String::as_str).collect();
    let source = declared.source.iter().map(String::as_str).collect();
    let ini = declared
        .ini
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    (names, source, ini)
}

fn list_tests(
    options: &Options,
    runner: &Runner,
    bootstrap: Option<&Path>,
    declared: &Declared,
    selection: Option<&str>,
    files: &[String],
    kind: ListKind,
) -> Result<u8, String> {
    let (names, source, ini) = declared_lists(declared);
    let excluded: Vec<&str> = options.exclude_filter.iter().map(String::as_str).collect();
    let mut entries: Vec<Value> = Vec::new();
    for file in files {
        let asked = Asked {
            filter: options.filter.as_deref(),
            exclude: &excluded,
            coverage: None,
            observe: None,
            memo: None,
            selection,
            repeat: 1,
            retries: 0,
            stop_on_failure: false,
            shard: None,
            list_only: true,
            line: options.line,
            heading_group: None,
            ini: &[],
        };
        let declarations = Declarations {
            names: &names,
            source: &source,
            ini: &ini,
            browser: declared.browser.as_deref(),
        };
        let output = runner
            .command(
                &options.php,
                &options.root,
                bootstrap,
                &declarations,
                &asked,
                file,
            )
            .output()
            .map_err(|e| format!("{} did not start: {e}", options.php))?;
        if !output.status.success() {
            return Err(format!(
                "listing {file}: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            if line.trim().is_empty() {
                continue;
            }
            let entry: Value =
                serde_json::from_str(line).map_err(|e| format!("listing {file}: {e}"))?;
            entries.push(entry);
        }
    }
    match kind {
        ListKind::Json => {
            let document = serde_json::json!({"version": 1, "tests": entries});
            println!(
                "{}",
                serde_json::to_string_pretty(&document).map_err(|e| e.to_string())?
            );
        }
        ListKind::Files => {
            let mut seen = BTreeSet::new();
            for entry in &entries {
                if let Some(file) = entry["file"].as_str()
                    && seen.insert(file.to_owned())
                {
                    println!("{file}");
                }
            }
        }
        ListKind::Tests | ListKind::Ids => {
            for entry in &entries {
                if let Some(id) = entry["id"].as_str() {
                    println!("{id}");
                }
            }
        }
    }
    Ok(0)
}

fn emit_suite_finish<W: Write>(
    stream: &mut Option<Writer<W>>,
    file: &str,
    counts: Map<String, Value>,
    left_out: u64,
) -> Result<(), String> {
    emit(
        stream,
        "suite:finish",
        [
            ("file", Value::from(file.to_owned())),
            ("counts", Value::Object(counts)),
            ("left_out", Value::from(left_out)),
        ],
    )
}

fn run_start_payload(files: usize, jobs: usize, declared: &Declared) -> Vec<(&'static str, Value)> {
    vec![
        ("files", Value::from(files)),
        ("jobs", Value::from(jobs)),
        ("declared", Value::from(declared.to_string())),
    ]
}

fn check_payload(check: &checks::Finished) -> Vec<(&'static str, Value)> {
    let mut payload = vec![
        ("name", Value::from(check.name.clone())),
        ("outcome", Value::from(check.outcome)),
        ("duration", Value::from(check.duration)),
    ];
    if !check.reason.is_empty() {
        payload.push(("reason", Value::from(check.reason.clone())));
    }
    payload
}

fn emit<W: Write, K: AsRef<str>>(
    stream: &mut Option<Writer<W>>,
    name: &str,
    payload: impl IntoIterator<Item = (K, Value)>,
) -> Result<(), String> {
    match stream {
        Some(writer) => writer
            .emit(name, payload)
            .map(drop)
            .map_err(|e| format!("the event stream: {e}")),
        None => Ok(()),
    }
}

/// What the run came to.
#[derive(Default)]
struct Tally {
    counts: BTreeMap<String, u64>,
    /// Tests the filter left out.
    left_out: u64,
    /// Tests that neither passed nor skipped: id, outcome, message.
    noted: Vec<(String, String, String)>,
    /// Files whose runner did not end with 0: file, code, stderr.
    broken: Vec<(String, Option<i32>, String)>,
    /// What runners that ended well wrote to stderr: file, text.
    said: Vec<(String, String)>,
    strays: Vec<(String, String)>,
}

impl Tally {
    fn event(&mut self, frame: Frame) {
        if frame.event == "suite:finish" {
            self.left_out += frame
                .payload
                .get("left_out")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            return;
        }
        if frame.event != "test:finish" {
            return;
        }
        let text = |field: &str| {
            frame
                .payload
                .get(field)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        self.finished(text("id"), text("outcome"), text("message"));
    }

    fn finished(&mut self, id: String, outcome: String, message: String) {
        *self.counts.entry(outcome.clone()).or_default() += 1;
        if !matches!(outcome.as_str(), "pass" | "skip" | "cached") {
            self.noted.push((id, outcome, message));
        }
    }

    fn ended(&mut self, file: String, code: Option<i32>, stderr: String) {
        if code == Some(0) {
            if !stderr.trim().is_empty() {
                self.said.push((file, stderr));
            }
        } else {
            self.broken.push((file, code, stderr));
        }
    }

    /// 1 when a test ended as an outcome the rules call a defect, or a file
    /// did not load; else 0.
    fn exit_code(&self) -> u8 {
        let defect = self
            .counts
            .keys()
            .any(|name| rules().outcome(name).is_none_or(|outcome| outcome.defect));
        u8::from(defect || !self.broken.is_empty())
    }

    fn report(&mut self, out: &mut impl Write, files: usize, duration: f64) -> io::Result<()> {
        self.noted.sort();
        for (id, outcome, message) in &self.noted {
            writeln!(out, "{:<5} {id}", outcome.to_uppercase())?;
            for line in message.lines() {
                writeln!(out, "      {line}")?;
            }
        }
        self.broken.sort();
        for (file, code, stderr) in &self.broken {
            let code =
                code.map_or_else(|| "no exit code".to_owned(), |code| format!("exit {code}"));
            writeln!(out, "BROKE {file} ({code})")?;
            for line in stderr.lines() {
                writeln!(out, "      {line}")?;
            }
        }
        self.said.sort();
        for (file, stderr) in &self.said {
            let who = if crucible_js::is_test_file(file) {
                "node"
            } else {
                "PHP"
            };
            writeln!(out, "{who} said, running {file}:")?;
            for line in stderr.lines() {
                writeln!(out, "      {line}")?;
            }
        }
        for (file, line) in &self.strays {
            writeln!(out, "STRAY {file}: {line}")?;
        }

        // The counts in the rules' order of outcomes, then any word they lack.
        let known = rules().outcomes.iter().map(|outcome| outcome.name.as_str());
        let mut parts: Vec<String> = known
            .filter_map(|name| self.counts.get(name).map(|n| format!("{n} {name}")))
            .collect();
        parts.extend(
            self.counts
                .iter()
                .filter(|(name, _)| rules().outcome(name).is_none())
                .map(|(name, n)| format!("{n} {name}")),
        );
        let tests: u64 = self.counts.values().sum();
        writeln!(
            out,
            "{tests} tests in {files} files, {duration:.2} s: {}",
            parts.join(", ")
        )?;
        if self.left_out > 0 {
            writeln!(out, "{} tests left out by the filter", self.left_out)?;
        }
        if !self.broken.is_empty() {
            writeln!(out, "{} files did not load", self.broken.len())?;
        }
        Ok(())
    }
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut options = Options {
        root: std::env::current_dir().map_err(|e| e.to_string())?,
        php: "php".to_owned(),
        jobs: thread::available_parallelism().map_or(1, usize::from),
        events: None,
        filter: None,
        exclude_filter: Vec::new(),
        changed: None,
        related: Vec::new(),
        last_failed: false,
        coverage: false,
        observe: false,
        shard: None,
        repeat: 1,
        retries: 0,
        stop_on_failure: false,
        fail_on_skipped: false,
        fail_on_flaky: false,
        fail_on_all_issues: false,
        no_fail_on_empty: false,
        profile: false,
        update_snapshots: false,
        phpstan_init: false,
        watch: false,
        coverage_min: None,
        coverage_outputs: BTreeMap::new(),
        test_files_file: None,
        run_ids: Vec::new(),
        readers: readers::Asked::default(),
        report: run_report::Asked::default(),
        order: order::Asked::default(),
        plugins: plugins::Asked::default(),
        paths: Vec::new(),
        config: None,
        no_config: false,
        only: Vec::new(),
        no_gate: false,
        tags: Vec::new(),
        exclude_tags: Vec::new(),
        refs: Vec::new(),
        exclude_refs: Vec::new(),
        groups: Vec::new(),
        exclude_groups: Vec::new(),
        capabilities: false,
        list: None,
        line: None,
        no_cache: false,
        explain_cache: false,
        lock_timeout: Duration::from_secs(300),
    };
    while let Some(arg) = args.next() {
        let mut value = |name: &str| {
            args.next()
                .ok_or_else(|| format!("{name} needs a value\n{USAGE}"))
        };
        match arg.as_str() {
            "--filter" => {
                let pattern = value("--filter")?;
                if pattern.is_empty() {
                    return Err(format!(
                        "--filter takes a pattern, and this one is empty\n{USAGE}"
                    ));
                }
                options.filter = Some(pattern);
            }
            "--exclude-filter" => {
                let pattern = value("--exclude-filter")?;
                if pattern.is_empty() {
                    return Err(format!(
                        "--exclude-filter takes a pattern, and this one is empty\n{USAGE}"
                    ));
                }
                options.exclude_filter.push(pattern);
            }
            "--dirty" => options.changed = Some("HEAD".to_owned()),
            "--shard" => {
                let spec = value("--shard")?;
                let (part, of) = spec
                    .split_once('/')
                    .ok_or_else(|| format!("--shard takes M/N\n{USAGE}"))?;
                let part: usize = part
                    .parse()
                    .ok()
                    .filter(|p| *p > 0)
                    .ok_or_else(|| format!("--shard part must be above 0\n{USAGE}"))?;
                let of: usize = of
                    .parse()
                    .ok()
                    .filter(|o| *o > 0 && *o <= u32::MAX as usize)
                    .ok_or_else(|| {
                        format!("--shard count must be between 1 and {}\n{USAGE}", u32::MAX)
                    })?;
                if part > of {
                    return Err(format!("--shard M/N needs M <= N\n{USAGE}"));
                }
                options.shard = Some((part - 1, of));
            }
            "--fail-on-skipped" => options.fail_on_skipped = true,
            "--fail-on-flaky" => options.fail_on_flaky = true,
            "--fail-on-all-issues" => options.fail_on_all_issues = true,
            "--no-fail-on-empty-test-suite" => options.no_fail_on_empty = true,
            "--profile" => options.profile = true,
            "--repeat" => {
                options.repeat = value("--repeat")?
                    .parse()
                    .ok()
                    .filter(|repeat| *repeat > 0)
                    .ok_or_else(|| format!("--repeat takes a whole number above 0\n{USAGE}"))?;
            }
            "--retries" => {
                options.retries = value("--retries")?
                    .parse()
                    .map_err(|_| format!("--retries takes a whole number >= 0\n{USAGE}"))?;
            }
            "--stop-on-failure" => options.stop_on_failure = true,
            "--update-snapshots" => options.update_snapshots = true,
            "--phpstan-init" => options.phpstan_init = true,
            "--watch" => options.watch = true,
            "--test-files-file" => {
                options.test_files_file = Some(PathBuf::from(value("--test-files-file")?))
            }
            "--run-test-id" => options.run_ids.push(value("--run-test-id")?),
            "--test-id-filter-file" => {
                let path = value("--test-id-filter-file")?;
                let text = fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
                for line in text.lines() {
                    let line = line.split('#').next().unwrap_or("").trim();
                    if !line.is_empty() {
                        options.run_ids.push(line.to_owned());
                    }
                }
            }
            // Bare or with `=`, never taking the next argument: a path there stays a path.
            "--changed" => options.changed = Some("HEAD".to_owned()),
            flag if flag.starts_with("--changed=") => {
                let reference = &flag["--changed=".len()..];
                if reference.is_empty() {
                    return Err(format!("--changed= names no reference\n{USAGE}"));
                }
                options.changed = Some(reference.to_owned());
            }
            "--related" => options.related.push(PathBuf::from(value("--related")?)),
            "--last-failed" => options.last_failed = true,
            "--coverage" => options.coverage = true,
            "--min" => {
                let value = value("--min")?
                    .parse::<f64>()
                    .ok()
                    .filter(|min| (0.0..=100.0).contains(min))
                    .ok_or_else(|| format!("--min takes a percentage from 0 to 100\n{USAGE}"))?;
                options.coverage_min = Some(value);
                options.coverage = true;
            }
            flag @ ("--coverage-clover"
            | "--coverage-openclover"
            | "--coverage-crap4j"
            | "--coverage-cobertura") => {
                let path = PathBuf::from(value(flag)?);
                let key = flag.trim_start_matches("--coverage-").to_owned();
                options.coverage_outputs.insert(key, path);
                options.coverage = true;
            }
            "--observe-types" => options.observe = true,
            "--list-tests" => options.list = Some(ListKind::Tests),
            "--list-test-ids" => options.list = Some(ListKind::Ids),
            "--list-test-files" => options.list = Some(ListKind::Files),
            "--list-tests-json" => options.list = Some(ListKind::Json),
            "--tag" => options.tags.push(value("--tag")?),
            "--exclude-tag" => options.exclude_tags.push(value("--exclude-tag")?),
            "--group" => options.groups.push(value("--group")?),
            "--exclude-group" => options.exclude_groups.push(value("--exclude-group")?),
            "--ref" => {
                let pair = value("--ref")?;
                if !pair.contains('=') {
                    return Err(format!("--ref takes KEY=VALUE\n{USAGE}"));
                }
                options.refs.push(pair);
            }
            "--exclude-ref" => {
                let pair = value("--exclude-ref")?;
                if !pair.contains('=') {
                    return Err(format!("--exclude-ref takes KEY=VALUE\n{USAGE}"));
                }
                options.exclude_refs.push(pair);
            }
            "--no-cache" => options.no_cache = true,
            "--explain-cache" => options.explain_cache = true,
            "--lock-timeout" => {
                let seconds: f64 = value("--lock-timeout")?
                    .parse()
                    .map_err(|_| format!("--lock-timeout takes seconds\n{USAGE}"))?;
                if !seconds.is_finite() || seconds < 0.0 {
                    return Err(format!("--lock-timeout takes seconds >= 0\n{USAGE}"));
                }
                options.lock_timeout = Duration::from_secs_f64(seconds);
            }
            "--capabilities" => options.capabilities = true,
            "--only" => {
                let list = value("--only")?;
                for side in list.split(',') {
                    let side = side.trim().to_ascii_lowercase();
                    if side.is_empty() {
                        continue;
                    }
                    if !matches!(side.as_str(), "php" | "js") {
                        return Err(format!("--only takes php or js, got `{side}`\n{USAGE}"));
                    }
                    if !options.only.contains(&side) {
                        options.only.push(side);
                    }
                }
                if options.only.is_empty() {
                    return Err(format!("--only names no side\n{USAGE}"));
                }
            }
            "--no-gate" => options.no_gate = true,
            "--root" => options.root = PathBuf::from(value("--root")?),
            "--php" => options.php = value("--php")?,
            "--jobs" | "--parallel" => {
                options.jobs = value("--jobs")?
                    .parse()
                    .ok()
                    .filter(|jobs| *jobs > 0)
                    .ok_or_else(|| format!("--jobs takes a whole number above 0\n{USAGE}"))?;
            }
            "--events" => options.events = Some(PathBuf::from(value("--events")?)),
            "--config" => options.config = Some(PathBuf::from(value("--config")?)),
            "--no-config" => options.no_config = true,
            "--help" | "-h" => return Err(USAGE.to_owned()),
            flag if flag.starts_with("--") => {
                let taken = match options.readers.take(flag, || value(flag)) {
                    Some(taken) => Some(taken),
                    None => match options.report.take(flag, || value(flag)) {
                        Some(taken) => Some(taken),
                        None => match options.order.take(flag, || value(flag)) {
                            Some(taken) => Some(taken),
                            None => options.plugins.take(flag, || value(flag)),
                        },
                    },
                };
                match taken {
                    Some(taken) => taken?,
                    None => return Err(format!("no option {flag}\n{USAGE}")),
                }
            }
            path => {
                if let Some((base, at)) = path.rsplit_once(':')
                    && !base.is_empty()
                    && let Ok(line) = at.parse::<u64>()
                    && line > 0
                {
                    if options.line.is_some() {
                        return Err(format!("only one path:line can be given\n{USAGE}"));
                    }
                    options.line = Some(line);
                    options.paths.push(PathBuf::from(base));
                } else {
                    options.paths.push(PathBuf::from(path));
                }
            }
        }
    }
    if options.no_config && options.config.is_some() {
        return Err(format!(
            "--no-config and --config cannot be combined\n{USAGE}"
        ));
    }
    if options.line.is_some() && options.paths.len() != 1 {
        return Err(format!("path:line takes one path\n{USAGE}"));
    }
    options.root =
        paths::canonical(&options.root).map_err(|e| format!("{}: {e}", options.root.display()))?;
    if options.last_failed
        && (options.filter.is_some()
            || options.changed.is_some()
            || !options.related.is_empty()
            || !options.run_ids.is_empty()
            || options.test_files_file.is_some())
    {
        return Err(format!(
            "--last-failed cannot be combined with filters, explicit test selections, --changed, or --related\n{USAGE}"
        ));
    }
    if !options.run_ids.is_empty() {
        if options.filter.is_some() {
            return Err(format!(
                "--run-test-id and --filter cannot be combined\n{USAGE}"
            ));
        }
        options.filter = Some(test_ids_filter(&options.run_ids));
    }

    options
        .order
        .check()
        .map_err(|why| format!("{why}\n{USAGE}"))?;
    Ok(options)
}

fn test_ids_filter(ids: &[String]) -> String {
    let escaped: Vec<String> = ids
        .iter()
        .map(|id| {
            let mut out = String::new();
            for ch in id.chars() {
                if matches!(
                    ch,
                    '.' | '*'
                        | '+'
                        | '?'
                        | '^'
                        | '$'
                        | '{'
                        | '}'
                        | '('
                        | ')'
                        | '|'
                        | '['
                        | ']'
                        | '\\'
                        | '#'
                        | '~'
                ) {
                    out.push('\\');
                }
                out.push(ch);
            }
            out
        })
        .collect();
    format!("~^(?:{})$~", escaped.join("|"))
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
