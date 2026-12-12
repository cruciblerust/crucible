//! The JavaScript tier: the project's Vitest, or a runner that speaks its
//! command line, run by crucible and folded into the run as Crucible does
//! (its DESIGN, D-079, D-080, D-125). crucible starts `vitest run
//! --reporter=json --outputFile=FILE` in the root and reads each result as a
//! test of the run, `<file>::<full name>`, with its outcome, so a JavaScript
//! test shares the report and the exit code with a PHP one.
//!
//! Which tests run: a PATH that is a Vitest test file, or a folder holding
//! one, is passed to Vitest as its filter; a test file is one whose name
//! carries `.test.` or `.spec.`, Vitest's own naming. Under `--changed` and
//! `--related` the changed modules go to `vitest related`, whose module graph
//! picks the tests; a deletion, or a change to what configures the suite (a
//! package manifest or lockfile, Vite's or Vitest's configuration, a
//! TypeScript one, an `.env`), runs it whole; a change that is neither leaves
//! it out. `--filter` reaches Vitest as `--testNamePattern`.
//!
//! Never a silent pass: a Vitest that cannot start, writes no report, or
//! exits non-zero with no failing test reports a test that did not pass.

use std::fs;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::Value;

use crate::select::Change;

/// One test Vitest ran, as the run reports it.
pub struct Finished {
    pub id: String,
    pub outcome: &'static str,
    pub duration: f64,
    pub message: String,
}

/// What one Vitest run came to.
#[derive(Default)]
pub struct Ran {
    pub tests: Vec<Finished>,
    /// The test files it reported.
    pub files: usize,
    /// Tests the name filter left out, which Vitest reports as skipped.
    pub left_out: u64,
}

/// Which of the suite's tests a run asks for.
pub enum Scope {
    /// Every test file, or those the paths name.
    Run(Vec<String>),
    /// The tests Vitest's module graph finds reaching these changed files.
    Related(Vec<String>),
}

/// The package manifests and lockfiles: a dependency bump changes what the
/// tests import, whatever module they name.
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

/// The modules the Vite pipeline loads.
const MODULES: &[&str] = &[
    "js", "jsx", "ts", "tsx", "mjs", "cjs", "mts", "cts", "vue", "svelte", "astro", "css", "scss",
    "sass", "less",
];

/// Whether a file is a Vitest test file by its name.
pub fn is_test_file(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.contains(".test.") || name.contains(".spec.")
}

/// Whether the path, under the root, is a Vitest test file or a folder
/// holding one; dependencies and hidden folders are not searched.
pub fn holds_tests(root: &Path, path: &Path) -> bool {
    let absolute = if path.is_absolute() {
        path.to_owned()
    } else {
        root.join(path)
    };
    if absolute.is_file() {
        return is_test_file(&absolute.to_string_lossy());
    }
    let Ok(entries) = fs::read_dir(&absolute) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || name == "node_modules" || name == "vendor" {
            return false;
        }
        let path = entry.path();
        if path.is_dir() {
            holds_tests(root, &path)
        } else {
            is_test_file(&name)
        }
    })
}

/// The scope a change gives the suite, and what the run says about it; none
/// when the change reaches no JavaScript.
pub fn impact(root: &Path, change: &Change, widened: bool) -> (Option<Scope>, String) {
    if widened {
        return (
            Some(Scope::Run(Vec::new())),
            "Vitest runs whole: every test runs".to_owned(),
        );
    }
    if let Some(deleted) = change.deleted.iter().next() {
        return (
            Some(Scope::Run(Vec::new())),
            format!("Vitest runs whole: {deleted} was deleted"),
        );
    }
    if let Some(folder) = change.files.iter().find(|file| root.join(file).is_dir()) {
        return (
            Some(Scope::Run(Vec::new())),
            format!("Vitest runs whole: {folder} is a folder, a gitlink"),
        );
    }
    if let Some(configures) = change.files.iter().find(|file| configures(file)) {
        return (
            Some(Scope::Run(Vec::new())),
            format!("Vitest runs whole: {configures} configures it"),
        );
    }
    let modules: Vec<String> = change
        .files
        .iter()
        .filter(|file| is_module(file))
        .cloned()
        .collect();
    if modules.is_empty() {
        return (None, "Vitest is left out: no JavaScript changed".to_owned());
    }
    let note = format!("Vitest runs what reaches {} changed modules", modules.len());
    (Some(Scope::Related(modules)), note)
}

fn configures(file: &str) -> bool {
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

/// Runs the suite: `binary`, relative to the root, or the project's own
/// `node_modules/.bin/vitest`.
pub fn run(root: &Path, binary: Option<&str>, scope: &Scope, filter: Option<&str>) -> Ran {
    let binary = binary.map_or_else(
        || root.join("node_modules/.bin/vitest"),
        |binary| root.join(binary),
    );
    let report = std::env::temp_dir().join(format!("crucible-vitest-{}.json", std::process::id()));
    let _ = fs::remove_file(&report);
    let mut command = Command::new(&binary);
    match scope {
        Scope::Run(paths) => command.arg("run").args(paths),
        Scope::Related(files) => command.arg("related").args(files).arg("--run"),
    };
    command
        .arg("--reporter=json")
        .arg(format!("--outputFile={}", report.display()));
    if let Some(filter) = filter {
        command.arg(format!("--testNamePattern={}", pattern(filter)));
    }
    let spawned = command
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(e) => {
            return Ran::broken(
                "error",
                format!("Vitest could not be started, {}: {e}", binary.display()),
            );
        }
    };
    let mut stderr = String::new();
    if let Some(mut pipe) = child.stderr.take() {
        let _ = pipe.read_to_string(&mut stderr);
    }
    let code = child.wait().ok().and_then(|status| status.code());
    let text = fs::read_to_string(&report).ok();
    let _ = fs::remove_file(&report);
    let tail = stderr.trim();

    let Some(decoded) = text.and_then(|text| serde_json::from_str::<Value>(&text).ok()) else {
        return Ran::broken(
            "error",
            format!(
                "Vitest wrote no JSON report.{}",
                if tail.is_empty() {
                    String::new()
                } else {
                    format!("\n{tail}")
                }
            ),
        );
    };
    let mut ran = read(&decoded, root, filter);
    // The exit code is the backstop for a failure the report does not name.
    if code != Some(0)
        && !ran
            .tests
            .iter()
            .any(|test| test.outcome == "fail" || test.outcome == "error")
    {
        let code = code.map_or_else(|| "no exit code".to_owned(), |code| format!("exit {code}"));
        ran.tests.push(Finished {
            id: "vitest".to_owned(),
            outcome: "fail",
            duration: 0.0,
            message: format!(
                "Vitest ended with {code}{}",
                if tail.is_empty() {
                    ".".to_owned()
                } else {
                    format!(":\n{tail}")
                }
            ),
        });
    }
    ran
}

impl Ran {
    fn broken(outcome: &'static str, message: String) -> Self {
        Self {
            tests: vec![Finished {
                id: "vitest".to_owned(),
                outcome,
                duration: 0.0,
                message,
            }],
            files: 0,
            left_out: 0,
        }
    }
}

/// The report's tests, Jest's shape: `testResults` a file each, its
/// `assertionResults` a test each.
fn read(decoded: &Value, root: &Path, filter: Option<&str>) -> Ran {
    let prefixes: Vec<String> = [
        root.to_owned(),
        crate::paths::canonical(root).unwrap_or_else(|_| root.to_owned()),
    ]
    .iter()
    .map(|path| format!("{}/", path.display()))
    .collect();
    let mut ran = Ran::default();
    for file in decoded
        .get("testResults")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let name = file.get("name").and_then(Value::as_str).unwrap_or_default();
        let relative = prefixes
            .iter()
            .find_map(|prefix| name.strip_prefix(prefix.as_str()))
            .unwrap_or(name)
            .to_owned();
        if relative.is_empty() {
            continue;
        }
        ran.files += 1;
        let mut failed = false;
        for test in file
            .get("assertionResults")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let text = |field: &str| {
                test.get(field)
                    .and_then(Value::as_str)
                    .filter(|text| !text.is_empty())
            };
            let Some(full) = text("fullName").or_else(|| text("title")) else {
                continue;
            };
            let outcome = match text("status") {
                Some("passed") => "pass",
                Some("failed") => "fail",
                Some("todo") => "incomplete",
                _ => "skip",
            };
            // A test the name filter left out comes back skipped, or todo: it was not asked for.
            if (outcome == "skip" || outcome == "incomplete")
                && filter.is_some_and(|filter| !names(filter, full))
            {
                ran.left_out += 1;
                continue;
            }
            let message = if outcome == "fail" {
                let messages: Vec<&str> = test
                    .get("failureMessages")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .filter(|message| !message.is_empty())
                    .collect();
                if messages.is_empty() {
                    "The Vitest test failed.".to_owned()
                } else {
                    messages.join("\n\n")
                }
            } else {
                String::new()
            };
            failed |= outcome == "fail";
            let duration = test.get("duration").and_then(Value::as_f64).unwrap_or(0.0) / 1000.0;
            ran.tests.push(Finished {
                id: format!("{relative}::{full}"),
                outcome,
                duration,
                message,
            });
        }
        // A file that crashed, or whose setup threw, has no failing test to say so.
        if !failed && file.get("status").and_then(Value::as_str) == Some("failed") {
            let message = file
                .get("message")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|m| !m.is_empty());
            ran.tests.push(Finished {
                id: format!("{relative}::test file"),
                outcome: "fail",
                duration: 0.0,
                message: message.unwrap_or("The Vitest test file failed.").to_owned(),
            });
        }
    }
    ran
}

/// `--filter` as Vitest's `--testNamePattern`: a delimited regular
/// expression gives its body; anything else is a case-insensitive part of
/// the name, `*` any run of characters.
fn pattern(filter: &str) -> String {
    if let Some(body) = delimited(filter) {
        return if body.is_empty() {
            ".*".to_owned()
        } else {
            body.to_owned()
        };
    }
    filter
        .split('*')
        .map(|part| {
            part.chars()
                .map(|c| match c {
                    c if c.is_ascii_alphabetic() => {
                        format!("[{}{}]", c.to_ascii_lowercase(), c.to_ascii_uppercase())
                    }
                    c if "\\^$.|?*+()[]{}/-".contains(c) => format!("\\{c}"),
                    c => c.to_string(),
                })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join(".*")
}

/// The body of a filter written as a PHP regular expression: a delimiter that
/// is no letter, digit, backslash or space, the same one closing it (or its
/// bracket's pair), and only modifiers after.
fn delimited(filter: &str) -> Option<&str> {
    let open = filter.chars().next()?;
    if open.is_alphanumeric() || open == '\\' || open.is_whitespace() {
        return None;
    }
    let close = match open {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        '<' => '>',
        other => other,
    };
    let end = filter.rfind(close).filter(|end| *end > 0)?;
    filter[end + close.len_utf8()..]
        .chars()
        .all(|modifier| "imsxuUXJADSn".contains(modifier))
        .then(|| &filter[open.len_utf8()..end])
}

/// Whether the filter names the test. A regular expression cannot be read
/// here, so a skipped test under one counts as left out.
fn names(filter: &str, name: &str) -> bool {
    if delimited(filter).is_some() {
        return false;
    }
    let name = name.to_lowercase();
    let mut at = 0;
    for part in filter.to_lowercase().split('*') {
        match name[at..].find(part) {
            Some(found) => at += found + part.len(),
            None => return false,
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_filter_reaches_vitest_as_its_name_pattern() {
        assert_eq!(pattern("Add 1"), "[aA][dD][dD] 1");
        assert_eq!(pattern("a*b.c"), "[aA].*[bB]\\.[cC]");
        assert_eq!(pattern("/adds? one/i"), "adds? one");
        assert_eq!(pattern("#x#"), "x");
        assert_eq!(
            pattern("/never closed"),
            "\\/[nN][eE][vV][eE][rR] [cC][lL][oO][sS][eE][dD]"
        );
    }

    #[test]
    fn a_part_of_the_name_names_a_test_in_any_case_and_a_star_any_run() {
        assert!(names("adds", "math > Adds one"));
        assert!(names("math*one", "math > adds one"));
        assert!(!names("one*math", "math > adds one"));
        assert!(!names("/adds/", "math > adds one"));
    }

    #[test]
    fn what_configures_the_suite_runs_it_whole_and_a_module_runs_what_reaches_it() {
        assert!(
            configures("package.json")
                && configures("web/vite.config.ts")
                && configures("tsconfig.app.json")
                && configures(".env.testing")
        );
        assert!(!configures("vite.config.json") && !configures("resources/js/app.js"));
        assert!(
            is_module("resources/js/app.js")
                && is_module("resources/css/a.CSS")
                && !is_module("app/A.php")
        );
        assert!(
            is_test_file("tests/a.test.md")
                && is_test_file("src/b.spec.ts")
                && !is_test_file("tests/test.md")
        );
    }
}
