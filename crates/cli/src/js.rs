//! The JavaScript side: a project's test files run on warm workers that
//! speak Crucible's event stream (`crates/js/PROTOCOL.md`), crucible's own
//! runner or the one `crucible.toml` names (`declared::Js`), folded into the
//! run as the PHP files are: the same stream, report and exit code.
//!
//! Which files: every `*.crucible.md` holding a `js`/`ts` fence; standalone
//! scripts under the run's paths are discovered only when a `[scan] js` glob
//! matches them. Dependencies and hidden folders are left out either way.
//! A document's `crucible.js_runner` frontmatter picks `built-in` or a named
//! `[js.runners.<name>]` worker for that document; the project default is
//! `[js] runner`.
//! Under `--changed` and `--related`, nothing JavaScript changed leaves them
//! out; a deletion, a folder or a change to what configures them runs them
//! all; changed modules run the test files whose imports reach them
//! (`crucible_js::graph`), read in Rust with Oxc, no node started.
//!
//! Each worker gets V8's compile cache under the run's cache folder
//! (`NODE_COMPILE_CACHE`), so a module node compiled in one run, the
//! project's Vite included, is not compiled again in the next.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::thread;

use crucible_js::pool::{self, Said};

use crate::Message;
use crate::declared::{Js, JsTest};
use crate::js_cache::JsResultCache;
use crate::result_cache::CachedTest;
use crate::select::Change;

/// The JavaScript test files under `path`, relative to the root. Every
/// `*.crucible.md` holding a `js`/`ts` fence is included; standalone script
/// files are included only when a `[scan] js` glob matches them, and
/// [`filter`] narrows the list to `[js] include`/`exclude`.
pub fn collect(root: &Path, path: &Path, found: &mut Vec<String>, scan: &[String]) {
    let absolute = root.join(path);
    if absolute.is_file() {
        let relative = relative(root, &absolute);
        if js_test_file(&absolute, &relative, scan) {
            found.push(relative);
        }
        return;
    }
    let Ok(entries) = fs::read_dir(&absolute) else {
        return;
    };
    let mut entries: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    entries.sort();
    for entry in entries {
        let name = entry
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        if name.starts_with('.') || name == "node_modules" || name == "vendor" {
            continue;
        }
        if entry.is_dir() {
            collect(root, &entry, found, scan);
        } else {
            let relative = relative(root, &entry);
            if js_test_file(&entry, &relative, scan) {
                found.push(relative);
            }
        }
    }
}

fn js_test_file(path: &Path, relative_name: &str, scan: &[String]) -> bool {
    let name = relative_name.rsplit('/').next().unwrap_or(relative_name);
    if name.ends_with(".crucible.md") {
        return std::fs::read_to_string(path)
            .is_ok_and(|text| crucible_js::markdown_has_script(&text));
    }
    if name.ends_with(".json") || !crucible_js::is_script(name) {
        return false;
    }
    scan.iter()
        .any(|pattern| crucible_rules::glob::matches(pattern, relative_name))
}

/// Standalone scripts anywhere under `root` matching a `[scan] js` glob,
/// skipping hidden folders, `node_modules`, `vendor` and `target`. Markdown
/// documents still come from the configured paths through [`collect`].
pub fn scan(root: &Path, scan: &[String], found: &mut Vec<String>) {
    if scan.is_empty() {
        return;
    }
    let mut by_prefix: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for pattern in scan {
        by_prefix
            .entry(crucible_rules::glob::root_prefix(pattern))
            .or_default()
            .push(pattern.clone());
    }
    for (prefix, patterns) in by_prefix {
        let start = if prefix.is_empty() {
            root.to_path_buf()
        } else {
            root.join(prefix.trim_end_matches('/'))
        };
        if start.is_dir() {
            walk(root, &start, &patterns, found);
        }
    }
}

fn walk(root: &Path, dir: &Path, scan: &[String], found: &mut Vec<String>) {
    for entry in crate::paths::sorted_entries(dir) {
        let name = entry
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        if name.starts_with('.') || matches!(name.as_str(), "node_modules" | "vendor" | "target") {
            continue;
        }
        if entry.is_dir() {
            walk(root, &entry, scan, found);
        } else {
            let relative = relative(root, &entry);
            if relative.ends_with(".crucible.md") {
                continue;
            }
            let name = relative.rsplit('/').next().unwrap_or(&relative);
            if !name.ends_with(".json")
                && crucible_js::is_script(name)
                && scan
                    .iter()
                    .any(|pattern| crucible_rules::glob::matches(pattern, &relative))
            {
                found.push(relative);
            }
        }
    }
}

fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

const MANIFESTS: &[&str] = &[
    "package.json",
    "package-lock.json",
    "npm-shrinkwrap.json",
    "yarn.lock",
    "pnpm-lock.yaml",
    "bun.lock",
    "bun.lockb",
    "pnpm-workspace.yaml",
    "nx.json",
    "turbo.json",
    ".npmrc",
    "jsconfig.json",
];

const MODULES: &[&str] = &[
    "js", "jsx", "ts", "tsx", "mjs", "cjs", "mts", "cts", "vue", "svelte", "astro", "css", "scss",
    "sass", "less",
];

pub(crate) fn configures(file: &str) -> bool {
    let name = file.rsplit('/').next().unwrap_or(file);
    let stem_is = |stems: &[&str]| {
        stems.iter().any(|stem| {
            name.strip_prefix(stem).is_some_and(|rest| {
                ["js", "ts", "mjs", "cjs", "mts", "cts"]
                    .iter()
                    .any(|ext| rest.strip_prefix('.') == Some(ext))
            })
        })
    };
    MANIFESTS.contains(&name)
        || stem_is(&["vitest.config", "vite.config", "vitest.workspace"])
        || (name.starts_with("tsconfig") && name.ends_with(".json"))
        || name == ".env"
        || name.starts_with(".env.")
}

fn is_module(file: &str) -> bool {
    file.rsplit_once('.')
        .is_some_and(|(_, ext)| MODULES.contains(&ext.to_ascii_lowercase().as_str()))
}

/// The files a change runs, of `files`, and what the run says about it.
pub fn impact(
    root: &Path,
    change: &Change,
    widened: bool,
    files: &[String],
) -> (Vec<String>, String) {
    if widened {
        return (
            files.to_vec(),
            "the JavaScript side runs whole: every test runs".to_owned(),
        );
    }
    if let Some(deleted) = change.deleted.iter().next() {
        return (
            files.to_vec(),
            format!("the JavaScript side runs whole: {deleted} was deleted"),
        );
    }
    if let Some(folder) = change.files.iter().find(|file| root.join(file).is_dir()) {
        return (
            files.to_vec(),
            format!("the JavaScript side runs whole: {folder} is a folder, a gitlink"),
        );
    }
    if let Some(changed) = change.files.iter().find(|file| configures(file)) {
        return (
            files.to_vec(),
            format!("the JavaScript side runs whole: {changed} configures it"),
        );
    }
    let modules: Vec<String> = change
        .files
        .iter()
        .filter(|file| is_module(file))
        .cloned()
        .collect();
    if modules.is_empty() {
        return (
            Vec::new(),
            "the JavaScript side is left out: no JavaScript changed".to_owned(),
        );
    }
    let selected = crucible_js::graph::affected(root, files, &modules);
    let note = format!(
        "the JavaScript side runs the {} of {} test files that reach {} changed modules",
        selected.len(),
        files.len(),
        modules.len()
    );
    (selected, note)
}

/// Keep the discovered JavaScript test files the project's `include` and
/// `exclude` patterns allow: the same globs apply to `*.crucible.md` documents
/// and standalone script files.
pub fn filter(files: &mut Vec<String>, test: &JsTest) {
    files.retain(|file| {
        let normalized = file.replace('\\', "/");
        let normalized = normalized.strip_prefix("./").unwrap_or(&normalized);
        if test
            .exclude
            .iter()
            .any(|pattern| crucible_rules::glob::matches(pattern, normalized))
        {
            return false;
        }
        test.include.as_ref().is_none_or(|patterns| {
            patterns
                .iter()
                .any(|pattern| crucible_rules::glob::matches(pattern, normalized))
        })
    });
}

/// One runner pool's files: what starts the pool, and the files it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerGroup {
    /// `built-in` or the named runner.
    pub name: String,
    /// The external worker script; none means Crucible's built-in runner.
    pub script: Option<String>,
    /// The node binary for this pool.
    pub node: String,
    pub files: Vec<String>,
}

/// The merged frontmatter contexts of `files`, read and validated once per
/// file. Runner grouping and the worker's `meta()` file both read this map.
pub fn contexts(
    root: &Path,
    files: &[String],
) -> Result<BTreeMap<String, serde_json::Value>, String> {
    let mut map = BTreeMap::new();
    for file in files {
        let context = crucible_rules::frontmatter::context_for(root, file)?;
        map.insert(file.clone(), serde_json::Value::Object(context));
    }
    Ok(map)
}

/// Group `files` by their effective runner using contexts already read by
/// [`contexts`]: `crucible.js_runner` in root, ancestor scope or document
/// frontmatter overrides `[js] runner`. Every value must be `built-in` or a
/// name declared under `[js.runners.<name>]`.
pub fn groups_with(
    declared: &Js,
    files: &[String],
    contexts: &BTreeMap<String, serde_json::Value>,
) -> Result<Vec<RunnerGroup>, String> {
    let mut groups: BTreeMap<String, RunnerGroup> = BTreeMap::new();
    for file in files {
        let context = contexts
            .get(file)
            .and_then(serde_json::Value::as_object)
            .cloned()
            .unwrap_or_default();
        let name = match context.get("js_runner") {
            Some(serde_json::Value::String(name)) if !name.trim().is_empty() => name.clone(),
            Some(_) => {
                return Err(format!(
                    "{file}: frontmatter `crucible.js_runner` is no runner name"
                ));
            }
            None => declared.runner.clone(),
        };
        if !groups.contains_key(&name) {
            let (script, node) = if name == "built-in" {
                (None, declared.node.clone())
            } else {
                let Some(runner) = declared.runners.get(&name) else {
                    let mut known = vec!["built-in".to_owned()];
                    known.extend(declared.runners.keys().cloned());
                    return Err(format!(
                        "{file}: js_runner `{name}` names no [js.runners.{name}] (known: {})",
                        known.join(", ")
                    ));
                };
                (
                    Some(runner.script.clone()),
                    runner.node.clone().or_else(|| declared.node.clone()),
                )
            };
            groups.insert(
                name.clone(),
                RunnerGroup {
                    name: name.clone(),
                    script,
                    node: node.unwrap_or_else(|| "node".to_owned()),
                    files: Vec::new(),
                },
            );
        }
        groups
            .get_mut(&name)
            .expect("the group was inserted")
            .files
            .push(file.clone());
    }
    Ok(groups.into_values().collect())
}

/// What starts the run's workers.
pub struct Start<'a> {
    pub runner: &'a crucible_js::Runner,
    pub root: &'a Path,
    pub filter: Option<&'a str>,
    /// `--exclude-filter` patterns, read like `filter`.
    pub exclude_filter: &'a [String],
    /// The external worker script; none means Crucible's own runner.
    pub script: Option<&'a str>,
    /// The `node` binary that starts the pool.
    pub node: &'a str,
    /// The folder V8's compile cache lives in.
    pub compile_cache: PathBuf,
    /// Where each file's raw coverage goes, under `--coverage`.
    pub coverage: Option<PathBuf>,
    /// The merged frontmatter context per file, as JSON.
    pub meta_file: Option<PathBuf>,
    /// The project's TOML config file (`CRUCIBLE_CONFIG_FILE`); none: no config.
    pub config_file: Option<PathBuf>,
    /// Rewrite existing JS file snapshots instead of failing a mismatch.
    pub update_snapshots: bool,
    /// Number of times to run each selected test.
    pub repeat: usize,
    /// Additional attempts for a failing test.
    pub retries: usize,
    /// Run only tests assigned to this stable shard.
    pub shard: Option<(usize, usize)>,
    /// Stop this file after its first failed test.
    pub stop_on_failure: bool,
    /// The JavaScript result cache, when this run reuses clean results.
    pub result_cache: Option<std::sync::Arc<JsResultCache>>,
    /// Say on stderr why each file's result was or was not stored.
    pub explain_cache: bool,
}

/// Write the merged frontmatter context per JavaScript test file for the
/// runner's `meta()`, or None when no file has any context.
pub fn write_meta(
    cache: &Path,
    contexts: &BTreeMap<String, serde_json::Value>,
) -> Result<Option<PathBuf>, String> {
    let map: serde_json::Map<String, serde_json::Value> = contexts
        .iter()
        .filter(|(_, context)| context.as_object().is_some_and(|map| !map.is_empty()))
        .map(|(file, context)| (file.clone(), context.clone()))
        .collect();
    if map.is_empty() {
        return Ok(None);
    }
    let path = cache.join("js-meta.json");
    let text = serde_json::to_string(&serde_json::Value::Object(map)).map_err(|e| e.to_string())?;
    crate::cache::replace(&path, &text)?;
    Ok(Some(path))
}

impl Start<'_> {
    /// The `node` the workers run on.
    pub fn node(&self) -> &str {
        self.node
    }

    fn command(&self) -> Command {
        let mut command = match self.script {
            Some(script) => {
                self.runner
                    .external(self.node(), &self.root.join(script), self.root, self.filter)
            }
            None => self.runner.worker(self.node(), self.root, self.filter),
        };
        command.env("NODE_COMPILE_CACHE", &self.compile_cache);
        if !self.exclude_filter.is_empty() {
            command.env(
                "CRUCIBLE_EXCLUDE_FILTER",
                self.exclude_filter.join("\u{1f}"),
            );
        }
        if let Some(dir) = &self.coverage {
            command.env("CRUCIBLE_JS_COVERAGE", dir);
        }
        if let Some(meta) = &self.meta_file {
            command.env("CRUCIBLE_JS_META_FILE", meta);
        }
        command.env(
            "CRUCIBLE_CONFIG_FILE",
            self.config_file
                .as_deref()
                .map(|path| path.as_os_str())
                .unwrap_or_else(|| std::ffi::OsStr::new("")),
        );
        if self.update_snapshots {
            command.env("CRUCIBLE_JS_UPDATE_SNAPSHOTS", "1");
        }
        command.env("CRUCIBLE_REPEAT", self.repeat.to_string());
        command.env("CRUCIBLE_RETRIES", self.retries.to_string());
        if let Some((part, of)) = self.shard {
            command.env("CRUCIBLE_SHARD", format!("{}/{of}", part + 1));
        }
        if self.stop_on_failure {
            command.env("CRUCIBLE_STOP_ON_FAILURE", "1");
        }
        command
    }
}

/// Runs `files` on `jobs` workers and returns what they say, as the PHP
/// workers' messages; the channel closes when every file is done.
pub fn start(start: &Start<'_>, files: Vec<String>, jobs: usize) -> mpsc::Receiver<Message> {
    let (tx, rx) = mpsc::channel();
    let parts = Parts::of(start);
    thread::spawn(move || {
        let finished = std::sync::Mutex::new(BTreeMap::<String, Vec<CachedTest>>::new());
        let left_out = std::sync::Mutex::new(BTreeMap::<String, u64>::new());
        let explain = parts.explain_cache;
        let cache = parts.result_cache.clone();
        pool::run(
            || parts.command(),
            files,
            jobs,
            |said| {
                let message = match said {
                    Said::Event(frame) => {
                        if cache.is_some()
                            && frame.event == "suite:finish"
                            && let (Some(file), Some(count)) = (
                                frame
                                    .payload
                                    .get("file")
                                    .and_then(serde_json::Value::as_str),
                                frame
                                    .payload
                                    .get("left_out")
                                    .and_then(serde_json::Value::as_u64),
                            )
                        {
                            left_out
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .insert(file.to_owned(), count);
                        }
                        if let Some(cache) = cache.as_ref()
                            && frame.event == "test:finish"
                            && let (Some(id), Some(outcome)) = (
                                frame.payload.get("id").and_then(serde_json::Value::as_str),
                                frame
                                    .payload
                                    .get("outcome")
                                    .and_then(serde_json::Value::as_str),
                            )
                            && let Some((file, _)) = id.split_once("::")
                            && cache.knows(file)
                        {
                            let mut finished = finished
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            finished
                                .entry(file.to_owned())
                                .or_default()
                                .push(CachedTest {
                                    id: id.to_owned(),
                                    outcome: outcome.to_owned(),
                                    duration: frame
                                        .payload
                                        .get("duration")
                                        .and_then(serde_json::Value::as_f64)
                                        .unwrap_or(0.0),
                                });
                        }
                        Message::Event(frame)
                    }
                    Said::Stray { file, line } => Message::Stray { file, line },
                    Said::Done { file, code, stderr } => {
                        if let Some(cache) = cache.as_ref() {
                            let tests = finished
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .remove(&file)
                                .unwrap_or_default();
                            let left = left_out
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .remove(&file)
                                .unwrap_or(0);
                            if explain && cache.knows(&file) {
                                let reason = cache.why_not_stored(&file, code, &stderr, &tests);
                                eprintln!(
                                    "crucible: cache: {file}: {}",
                                    reason.unwrap_or("stored")
                                );
                            }
                            cache.save_clean(&file, code, &stderr, tests, left);
                        }
                        Message::Ended { file, code, stderr }
                    }
                };
                let _ = tx.send(message);
            },
        );
    });
    rx
}

/// A `Start`, owned, for the pool's thread.
struct Parts {
    runner: crucible_js::Runner,
    root: PathBuf,
    filter: Option<String>,
    exclude_filter: Vec<String>,
    script: Option<String>,
    node: String,
    compile_cache: PathBuf,
    coverage: Option<PathBuf>,
    meta_file: Option<PathBuf>,
    config_file: Option<PathBuf>,
    update_snapshots: bool,
    repeat: usize,
    retries: usize,
    stop_on_failure: bool,
    shard: Option<(usize, usize)>,
    result_cache: Option<std::sync::Arc<JsResultCache>>,
    explain_cache: bool,
}

impl Parts {
    fn of(start: &Start<'_>) -> Self {
        Self {
            runner: start.runner.clone(),
            root: start.root.to_owned(),
            filter: start.filter.map(str::to_owned),
            exclude_filter: start.exclude_filter.to_vec(),
            script: start.script.map(str::to_owned),
            node: start.node.to_owned(),
            compile_cache: start.compile_cache.clone(),
            coverage: start.coverage.clone(),
            meta_file: start.meta_file.clone(),
            config_file: start.config_file.clone(),
            update_snapshots: start.update_snapshots,
            repeat: start.repeat,
            retries: start.retries,
            stop_on_failure: start.stop_on_failure,
            shard: start.shard,
            result_cache: start.result_cache.clone(),
            explain_cache: start.explain_cache,
        }
    }

    fn command(&self) -> Command {
        Start {
            runner: &self.runner,
            root: &self.root,
            filter: self.filter.as_deref(),
            exclude_filter: &self.exclude_filter,
            script: self.script.as_deref(),
            node: &self.node,
            compile_cache: self.compile_cache.clone(),
            coverage: self.coverage.clone(),
            meta_file: self.meta_file.clone(),
            config_file: self.config_file.clone(),
            update_snapshots: self.update_snapshots,
            repeat: self.repeat,
            retries: self.retries,
            stop_on_failure: self.stop_on_failure,
            shard: self.shard,
            result_cache: None,
            explain_cache: false,
        }
        .command()
    }
}

/// Turns each file's raw V8 coverage (`<file>.v8.json`, the runner's) into
/// the artifact the PHP runners write, hashes included; a file with none
/// gets no artifact, so the merge names it.
pub fn coverage_artifacts(
    dir: &Path,
    root: &Path,
    files: &[String],
    source: &[String],
) -> Result<(), String> {
    let mut converter = crucible_js::coverage::Converter::new(root, source);
    for file in files {
        let raw = dir.join(format!("{}.v8.json", file.replace('/', "__")));
        let Ok(text) = std::fs::read_to_string(&raw) else {
            continue;
        };
        let raw_value: serde_json::Value =
            serde_json::from_str(&text).map_err(|e| format!("the coverage of {file}: {e}"))?;
        let mut artifact = converter.convert(dir, &raw_value);
        let mut named: Vec<String> = artifact["executable"]
            .as_object()
            .into_iter()
            .flat_map(|o| o.keys().cloned())
            .collect();
        for others in artifact["loaded"]
            .as_object()
            .into_iter()
            .flat_map(|o| o.values())
        {
            named.extend(
                others
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str().map(str::to_owned)),
            );
        }
        let mut hashes = serde_json::Map::new();
        for path in named {
            if let Ok(bytes) = std::fs::read(root.join(&path)) {
                hashes.insert(path, crate::cache::sha256::hex(&bytes).into());
            }
        }
        artifact["hashes"] = serde_json::Value::Object(hashes);
        std::fs::write(crate::coverage::artifact(dir, file), artifact.to_string())
            .map_err(|e| format!("the coverage of {file}: {e}"))?;
        let _ = std::fs::remove_file(raw);
    }
    let _ = std::fs::remove_dir_all(dir.join("sources"));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(files: &[&str], include: Option<&[&str]>, exclude: &[&str]) -> Vec<String> {
        let test = JsTest {
            include: include.map(|list| list.iter().map(|s| (*s).to_owned()).collect()),
            exclude: exclude.iter().map(|s| (*s).to_owned()).collect(),
            ..JsTest::default()
        };
        let mut files: Vec<String> = files.iter().map(|s| (*s).to_owned()).collect();
        filter(&mut files, &test);
        files
    }

    #[test]
    fn include_and_exclude_globs_filter_standalone_but_not_markdown() {
        let files = [
            "tests/a.test.mjs",
            "tests/deep/b.spec.ts",
            "tests/skip.test.mjs",
            "tests/M.crucible.md",
        ];
        assert_eq!(
            kept(&files, None, &[]),
            [
                "tests/a.test.mjs",
                "tests/deep/b.spec.ts",
                "tests/skip.test.mjs",
                "tests/M.crucible.md"
            ]
        );
        assert_eq!(
            kept(&files, Some(&["tests/**/*.test.mjs"]), &[]),
            ["tests/a.test.mjs", "tests/skip.test.mjs"]
        );
        assert_eq!(
            kept(
                &files,
                Some(&["tests/**/*.test.mjs", "tests/**/*.crucible.md"]),
                &[]
            ),
            [
                "tests/a.test.mjs",
                "tests/skip.test.mjs",
                "tests/M.crucible.md"
            ]
        );
        assert_eq!(
            kept(&files, None, &["**/skip.test.mjs"]),
            [
                "tests/a.test.mjs",
                "tests/deep/b.spec.ts",
                "tests/M.crucible.md"
            ]
        );
        assert_eq!(
            kept(
                &files,
                Some(&["**/*.{test,spec}.?(c|m)[jt]s?(x)"]),
                &["**/*.spec.*"]
            ),
            ["tests/a.test.mjs", "tests/skip.test.mjs"]
        );
        assert_eq!(
            kept(&files, None, &["tests/**/*.crucible.md"]),
            [
                "tests/a.test.mjs",
                "tests/deep/b.spec.ts",
                "tests/skip.test.mjs"
            ]
        );
    }
}
