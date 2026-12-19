//! Selecting test files by what changed, as Crucible does (its DESIGN, D-036
//! and D-041): `--changed[=REF]` asks git what differs from REF (HEAD by
//! default), the working tree and untracked files with it; `--related FILE`
//! names the changes itself. A test file runs when what it reaches holds a
//! changed file: the files its class names lead to (`runner/impact.php`), and
//! the files a coverage run saw its tests execute (`coverage-map.json`).
//!
//! When in doubt, everything runs, and the run says why: a deleted file, a
//! change to `composer.json` or `composer.lock`, to `crucible.toml`, to a
//! `crucible.md` scope, to the bootstrap, or to a declared environment file. A change under a
//! folder a declared `impact` rule names selects the test paths it names,
//! for what the graph cannot see: a stylesheet, a component, a static file.
//! Any other change no graph reaches, a file that is neither PHP nor a test
//! document, is named and selects nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crucible_php::{Runner, SUFFIX};
use serde_json::{Value, json};

use crate::declared::Declared;

/// What changed, relative to the project root.
#[derive(Debug, Default)]
pub struct Change {
    pub files: BTreeSet<String>,
    pub deleted: BTreeSet<String>,
    /// Changes outside the project root, which no test of it reaches.
    pub outside: usize,
}

/// The test files to run, and what the run should say about the choice.
pub struct Selection {
    pub files: Vec<String>,
    pub notes: Vec<String>,
}

/// What git says differs from `reference`: committed, staged and unstaged
/// changes, and untracked files, asked from the repository's top so a root
/// inside it sees the whole change.
pub fn changed(root: &Path, reference: &str) -> Result<Change, String> {
    let top = git(root, &["rev-parse", "--show-toplevel"])?;
    let top = crate::paths::canonical(&PathBuf::from(top.trim()))
        .map_err(|e| format!("git's top folder: {e}"))?;
    let inside = root.strip_prefix(&top).map_err(|_| {
        format!(
            "{} is outside its repository {}",
            root.display(),
            top.display()
        )
    })?;

    let mut change = Change::default();
    let mut add = |path: &str, deleted: bool| {
        let Ok(relative) = Path::new(path).strip_prefix(inside) else {
            change.outside += 1;
            return;
        };
        let relative = crate::paths::slashed(relative);
        if deleted {
            change.deleted.insert(relative);
        } else {
            change.files.insert(relative);
        }
    };

    let diff = git(
        &top,
        &["diff", "--name-status", "-z", "--no-renames", reference],
    )?;
    let mut fields = diff.split('\0').filter(|field| !field.is_empty());
    while let (Some(status), Some(path)) = (fields.next(), fields.next()) {
        add(path, status.starts_with('D'));
    }
    let untracked = git(
        &top,
        &[
            "ls-files",
            "--others",
            "--exclude-standard",
            "--full-name",
            "-z",
        ],
    )?;
    for path in untracked.split('\0').filter(|path| !path.is_empty()) {
        add(path, false);
    }
    Ok(change)
}

/// The files `--related` names, as changes: one that is not there counts as
/// deleted.
pub fn related(root: &Path, paths: &[PathBuf]) -> Change {
    let mut change = Change::default();
    for path in paths {
        let absolute = if path.is_absolute() {
            path.clone()
        } else {
            root.join(path)
        };
        let absolute = crate::paths::canonical(&absolute).unwrap_or(absolute);
        let Ok(relative) = absolute.strip_prefix(root) else {
            change.outside += 1;
            continue;
        };
        let relative = crate::paths::slashed(relative);
        if absolute.exists() {
            change.files.insert(relative);
        } else {
            change.deleted.insert(relative);
        }
    }
    change
}

/// The test files of `tests` that reach a change, in their order.
pub fn select(
    runner: &Runner,
    php: &str,
    root: &Path,
    declared: &Declared,
    cache: &Path,
    tests: &[String],
    change: &Change,
) -> Result<Selection, String> {
    let mut notes = Vec::new();
    if change.outside > 0 {
        notes.push(format!(
            "{} changes outside the project root reach no test of it",
            change.outside
        ));
    }
    if let Some(why) = widens(declared, change) {
        notes.push(format!("every test runs: {why}"));
        return Ok(Selection {
            files: tests.to_vec(),
            notes,
        });
    }

    // What the graph cannot see, the declared impact rules select.
    let mut selected: BTreeSet<String> = BTreeSet::new();
    let mut ruled: BTreeSet<&String> = BTreeSet::new();
    for (from, to) in &declared.impact {
        let hit: Vec<&String> = change
            .files
            .iter()
            .filter(|file| under(file, from))
            .collect();
        if hit.is_empty() {
            continue;
        }
        ruled.extend(hit);
        let reached: Vec<&String> = tests
            .iter()
            .filter(|test| to.iter().any(|path| under(test, path)))
            .collect();
        if reached.is_empty() {
            notes.push(format!(
                "the impact rule for {from} selects {}, which holds no test file",
                to.join(", ")
            ));
        }
        selected.extend(reached.into_iter().cloned());
    }

    let (graphed, named): (Vec<&String>, Vec<&String>) =
        change.files.iter().partition(|file| reachable(file));
    let named: Vec<&String> = named
        .into_iter()
        .filter(|file| !ruled.contains(file))
        .collect();
    if !named.is_empty() {
        let list: Vec<&str> = named.iter().map(|file| file.as_str()).collect();
        notes.push(format!(
            "{} changes no graph reaches select nothing: {}",
            named.len(),
            list.join(", ")
        ));
    }

    if !graphed.is_empty() {
        selected.extend(impact(runner, php, root, declared, tests, &graphed)?);
    }
    // What a coverage run saw each test file execute, one hop from it.
    for (test, files) in coverage_edges(cache) {
        if tests.contains(&test) && files.iter().any(|file| change.files.contains(file)) {
            selected.insert(test);
        }
    }

    Ok(Selection {
        files: tests
            .iter()
            .filter(|test| selected.contains(*test))
            .cloned()
            .collect(),
        notes,
    })
}

/// Why the change selects every test, if it does.
pub fn widens(declared: &Declared, change: &Change) -> Option<String> {
    if let Some(deleted) = change.deleted.iter().next() {
        return Some(format!(
            "{deleted} was deleted, and what depended on it cannot be read from it"
        ));
    }
    let mut environment: Vec<&str> = vec![
        "composer.json",
        "composer.lock",
        "crucible.toml",
        "tests/crucible.toml",
        "crucible.md",
    ];
    environment.extend(declared.bootstrap.as_deref());
    environment.extend(declared.environment.iter().map(String::as_str));
    environment
        .into_iter()
        .find(|file| change.files.contains(*file))
        .map(|file| format!("{file} changed, and every test reads it"))
}

/// Whether `file` is `path` or lies under it.
fn under(file: &str, path: &str) -> bool {
    file == path
        || file
            .strip_prefix(path)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// Whether the class graph can reach the file: PHP, or a test document.
fn reachable(file: &str) -> bool {
    file.ends_with(".php")
        || file.ends_with(SUFFIX)
        || file == "crucible.md"
        || file.ends_with("/crucible.md")
        || file == "crucible.toml"
        || file == "tests/crucible.toml"
}

fn impact(
    runner: &Runner,
    php: &str,
    root: &Path,
    declared: &Declared,
    tests: &[String],
    changed: &[&String],
) -> Result<Vec<String>, String> {
    let bootstrap = declared.bootstrap.as_ref().map(|path| root.join(path));
    let mut child = runner
        .impact(php, root, bootstrap.as_deref())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{php} did not start the impact reader: {e}"))?;
    let asked = json!({ "tests": tests, "changed": changed });
    child
        .stdin
        .take()
        .expect("stdin is piped")
        .write_all(asked.to_string().as_bytes())
        .map_err(|e| format!("the impact reader: {e}"))?;
    let output = child
        .wait_with_output()
        .map_err(|e| format!("the impact reader: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "the impact reader failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let answer: Value = serde_json::from_slice(&output.stdout)
        .map_err(|e| format!("the impact reader's answer: {e}"))?;
    Ok(answer["selected"]
        .as_array()
        .map(|files| {
            files
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default())
}

/// The edges a coverage run recorded (`coverage-map.json`, version 2): test
/// file ⇒ the source files its tests executed. A file of another version, or
/// none, is no edges. Shared by selection and the result cache.
pub(crate) fn coverage_edges(cache: &Path) -> BTreeMap<String, Vec<String>> {
    let Ok(text) = std::fs::read_to_string(cache.join("coverage-map.json")) else {
        return BTreeMap::new();
    };
    let Ok(map) = serde_json::from_str::<Value>(&text) else {
        return BTreeMap::new();
    };
    if map["version"] != 2 {
        return BTreeMap::new();
    }
    map["edges"]
        .as_object()
        .map(|edges| {
            edges
                .iter()
                .map(|(test, files)| {
                    let files = files
                        .as_array()
                        .map(|list| {
                            list.iter()
                                .filter_map(Value::as_str)
                                .map(str::to_owned)
                                .collect()
                        })
                        .unwrap_or_default();
                    (test.clone(), files)
                })
                .collect()
        })
        .unwrap_or_default()
}

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .map_err(|e| format!("git did not start: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}
