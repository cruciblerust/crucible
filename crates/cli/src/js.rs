//! The JavaScript side: a project's test files run on warm workers that
//! speak Crucible's event stream (`crates/js/PROTOCOL.md`), crucible's own
//! runner or the one `crucible.md` names (`declared::Js`), folded into the
//! run as the PHP files are: the same stream, report and exit code.
//!
//! Which files: every `*.test.*` and `*.spec.*` script under the run's paths
//! (`crucible_js::is_test_file`), dependencies and hidden folders left out.
//! Under `--changed` and `--related` the decision is the Vitest tier's
//! (`vitest::impact`): nothing JavaScript changed leaves them out; a
//! deletion, a folder or a change to what configures them runs them all;
//! changed modules run the test files whose imports reach them
//! (`crucible_js::graph`), read in Rust with Oxc, no node started.
//!
//! Each worker gets V8's compile cache under the run's cache folder
//! (`NODE_COMPILE_CACHE`), so a module node compiled in one run, the
//! project's Vite included, is not compiled again in the next.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::thread;

use crucible_js::pool::{self, Said};

use crate::Message;
use crate::declared::Js;
use crate::select::Change;

/// The JavaScript test files under `path`, relative to the root.
pub fn collect(root: &Path, path: &Path, found: &mut Vec<String>) {
    let absolute = root.join(path);
    if absolute.is_file() {
        if js_test_file(&absolute, &path.to_string_lossy()) {
            found.push(relative(root, &absolute));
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
            collect(root, &entry, found);
        } else if js_test_file(&entry, &name) {
            found.push(relative(root, &entry));
        }
    }
}

fn js_test_file(path: &Path, name: &str) -> bool {
    if crucible_js::is_test_file(name) {
        return true;
    }
    name.ends_with(".crucible.md")
        && std::fs::read_to_string(path).is_ok_and(|text| crucible_js::markdown_has_script(&text))
}

fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// The files a change runs, of `files`, and what the run says about it.
pub fn impact(
    root: &Path,
    change: &Change,
    widened: bool,
    files: &[String],
) -> (Vec<String>, String) {
    let (scope, note) = crate::vitest::impact(root, change, widened);
    let note = note.replacen("Vitest", "the JavaScript side", 1);
    match scope {
        None => (Vec::new(), note),
        Some(crate::vitest::Scope::Run(_)) => (files.to_vec(), note),
        Some(crate::vitest::Scope::Related(modules)) => {
            let selected = crucible_js::graph::affected(root, files, &modules);
            let note = format!(
                "the JavaScript side runs the {} of {} test files that reach {} changed modules",
                selected.len(),
                files.len(),
                modules.len()
            );
            (selected, note)
        }
    }
}

/// What starts the run's workers.
pub struct Start<'a> {
    pub runner: &'a crucible_js::Runner,
    pub declared: &'a Js,
    pub root: &'a Path,
    pub filter: Option<&'a str>,
    /// The folder V8's compile cache lives in.
    pub compile_cache: PathBuf,
    /// Where each file's raw coverage goes, under `--coverage`.
    pub coverage: Option<PathBuf>,
    /// The merged frontmatter context per file, as JSON.
    pub meta_file: Option<PathBuf>,
}

/// Write the merged frontmatter context of every JavaScript test file for
/// the runner's `meta()`, or None when no file has any context.
pub fn write_meta(root: &Path, cache: &Path, files: &[String]) -> Result<Option<PathBuf>, String> {
    let mut map = serde_json::Map::new();
    for file in files {
        let context = crucible_rules::frontmatter::context_for(root, file)?;
        if !context.is_empty() {
            map.insert(file.clone(), serde_json::Value::Object(context));
        }
    }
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
        self.declared.node.as_deref().unwrap_or("node")
    }

    fn command(&self) -> Command {
        let mut command = match &self.declared.runner {
            Some(runner) => {
                self.runner
                    .external(self.node(), &self.root.join(runner), self.root, self.filter)
            }
            None => self.runner.worker(self.node(), self.root, self.filter),
        };
        command.env("NODE_COMPILE_CACHE", &self.compile_cache);
        if let Some(dir) = &self.coverage {
            command.env("CRUCIBLE_JS_COVERAGE", dir);
        }
        if let Some(meta) = &self.meta_file {
            command.env("CRUCIBLE_JS_META_FILE", meta);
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
        pool::run(
            || parts.command(),
            files,
            jobs,
            |said| {
                let message = match said {
                    Said::Event(frame) => Message::Event(frame),
                    Said::Stray { file, line } => Message::Stray { file, line },
                    Said::Done { file, code, stderr } => Message::Ended { file, code, stderr },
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
    declared: Js,
    root: PathBuf,
    filter: Option<String>,
    compile_cache: PathBuf,
    coverage: Option<PathBuf>,
    meta_file: Option<PathBuf>,
}

impl Parts {
    fn of(start: &Start<'_>) -> Self {
        Self {
            runner: start.runner.clone(),
            declared: start.declared.clone(),
            root: start.root.to_owned(),
            filter: start.filter.map(str::to_owned),
            compile_cache: start.compile_cache.clone(),
            coverage: start.coverage.clone(),
            meta_file: start.meta_file.clone(),
        }
    }

    fn command(&self) -> Command {
        Start {
            runner: &self.runner,
            declared: &self.declared,
            root: &self.root,
            filter: self.filter.as_deref(),
            compile_cache: self.compile_cache.clone(),
            coverage: self.coverage.clone(),
            meta_file: self.meta_file.clone(),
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
