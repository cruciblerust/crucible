//! PHPStan type tests (`*.types.php`): every `assertType()`-family call and
//! every line carrying `// crucible-type-error <identifier>` is a test. One
//! PHPStan analysis over the declared paths decides them.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crucible_php::Runner;
use serde_json::Value;

use crate::declared::TypeTests;

pub struct TypeResult {
    pub id: String,
    pub outcome: &'static str,
    pub message: String,
}

struct Expected {
    file: String,
    line: u64,
    kind: ExpectedKind,
}

enum ExpectedKind {
    Assertion(String),
    TypeError(String),
}

pub fn run(
    runner: &Runner,
    php: &str,
    root: &Path,
    config: &TypeTests,
) -> (Vec<TypeResult>, usize) {
    let mut files = Vec::new();
    if let Err(why) = collect(root, &config.paths, &mut files) {
        return (
            vec![TypeResult {
                id: "types::files".to_owned(),
                outcome: "error",
                message: why,
            }],
            0,
        );
    }
    files.sort();
    files.dedup();
    let count = files.len();
    let mut expected = Vec::new();
    let mut file_results = Vec::new();
    for file in &files {
        let text = fs::read_to_string(root.join(file)).unwrap_or_default();
        let before = expected.len();
        for (index, raw) in text.lines().enumerate() {
            let line = index as u64 + 1;
            let comment = raw.find("//").map(|at| &raw[at + 2..]);
            if let Some(comment) = comment
                && let Some(id) = type_error_identifier(comment)
            {
                expected.push(Expected {
                    file: file.clone(),
                    line,
                    kind: ExpectedKind::TypeError(id),
                });
                continue;
            }
            let trimmed = raw.trim_start();
            if trimmed.starts_with("//") || trimmed.starts_with('*') || trimmed.starts_with("/*") {
                continue;
            }
            if let Some(name) = assertion_name(raw) {
                expected.push(Expected {
                    file: file.clone(),
                    line,
                    kind: ExpectedKind::Assertion(name),
                });
            }
        }
        if expected.len() == before {
            file_results.push(TypeResult {
                id: format!("{file}::no type assertions"),
                outcome: "error",
                message: "a type test file with no assertion tests nothing".to_owned(),
            });
        }
    }

    let binary = root.join("vendor/bin/phpstan");
    if !binary.is_file() {
        return (
            vec![TypeResult {
                id: "types::phpstan".to_owned(),
                outcome: "error",
                message: format!("PHPStan is not installed at {}", binary.display()),
            }],
            count,
        );
    }
    let wrapper = root.join(".crucible.cache/phpstan-types.neon");
    let user_config = config.phpstan.as_deref().unwrap_or("phpstan.neon");
    let user_path = if Path::new(user_config).is_absolute() {
        PathBuf::from(user_config)
    } else {
        root.join(user_config)
    };
    let extension = runner.dir().join("phpstan/extension.neon");
    let slashed = |path: &Path| path.display().to_string().replace('\\', "/");
    let includes = if user_path.is_file() {
        format!(
            "includes:\n  - {}\n  - {}\n",
            slashed(&user_path),
            slashed(&extension)
        )
    } else {
        format!("includes:\n  - {}\n", slashed(&extension))
    };
    let _ = fs::create_dir_all(wrapper.parent().unwrap_or(root));
    if let Err(error) = fs::write(&wrapper, includes) {
        return (
            vec![TypeResult {
                id: "types::phpstan".to_owned(),
                outcome: "error",
                message: format!("{}: {error}", wrapper.display()),
            }],
            count,
        );
    }
    let output = Command::new(php)
        .arg(&binary)
        .args([
            "analyse",
            "--error-format=json",
            "--no-progress",
            "--no-interaction",
        ])
        .arg(format!("--configuration={}", wrapper.display()))
        .arg(format!(
            "--autoload-file={}",
            runner.dir().join("phpstan/autoload.php").display()
        ))
        .args(&config.paths)
        .current_dir(root)
        .stdin(Stdio::null())
        .output();
    let output = match output {
        Ok(output) => output,
        Err(error) => {
            return (
                vec![TypeResult {
                    id: "types::phpstan".to_owned(),
                    outcome: "error",
                    message: format!("{php} did not start PHPStan: {error}"),
                }],
                count,
            );
        }
    };
    let Ok(report) = serde_json::from_slice::<Value>(&output.stdout) else {
        return (
            vec![TypeResult {
                id: "types::phpstan".to_owned(),
                outcome: "error",
                message: format!(
                    "PHPStan wrote no report\n{}",
                    String::from_utf8_lossy(&output.stderr).trim_end()
                ),
            }],
            count,
        );
    };

    let root_norm = root.display().to_string().replace('\\', "/");
    let mut findings: BTreeMap<String, BTreeMap<u64, Vec<(String, String)>>> = BTreeMap::new();
    for (file, entry) in report["files"].as_object().into_iter().flatten() {
        let normalized = file.replace('\\', "/");
        let relative = normalized
            .strip_prefix(&format!("{root_norm}/"))
            .unwrap_or(&normalized)
            .to_owned();
        for message in entry["messages"].as_array().into_iter().flatten() {
            let line = message["line"].as_u64().unwrap_or(0);
            let text = message["message"].as_str().unwrap_or_default().to_owned();
            let identifier = message["identifier"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            findings
                .entry(relative.clone())
                .or_default()
                .entry(line)
                .or_default()
                .push((identifier, text));
        }
    }
    let mut results = file_results;
    for file in &files {
        let file_findings = findings.get(file);
        let mut handled_lines: BTreeSet<u64> = BTreeSet::new();
        for item in expected.iter().filter(|item| &item.file == file) {
            handled_lines.insert(item.line);
            let at_line = file_findings
                .and_then(|map| map.get(&item.line))
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let (id, outcome, message) = match &item.kind {
                ExpectedKind::Assertion(name) => {
                    let id = format!("{file}::{name} line {}", item.line);
                    if at_line.is_empty() {
                        (id, "pass", String::new())
                    } else {
                        let detail = at_line
                            .iter()
                            .map(|(identifier, text)| {
                                if identifier.is_empty() {
                                    text.clone()
                                } else {
                                    format!("{text} [{identifier}]")
                                }
                            })
                            .collect::<Vec<_>>()
                            .join("; ");
                        (id, "fail", detail)
                    }
                }
                ExpectedKind::TypeError(wanted) => {
                    let id = format!("{file}::type-error {wanted} line {}", item.line);
                    if at_line.iter().any(|(identifier, _)| identifier == wanted) {
                        (id, "pass", String::new())
                    } else {
                        let got = if at_line.is_empty() {
                            "none reported".to_owned()
                        } else {
                            at_line
                                .iter()
                                .map(|(identifier, text)| format!("{identifier}: {text}"))
                                .collect::<Vec<_>>()
                                .join("; ")
                        };
                        (
                            id,
                            "fail",
                            format!(
                                "Expected PHPStan error `{wanted}` on line {}, got {got}.",
                                item.line
                            ),
                        )
                    }
                }
            };
            results.push(TypeResult {
                id,
                outcome,
                message,
            });
        }
        if let Some(map) = file_findings {
            for (line, at_line) in map {
                if handled_lines.contains(line) {
                    continue;
                }
                let detail = at_line
                    .iter()
                    .map(|(identifier, text)| {
                        if identifier.is_empty() {
                            text.clone()
                        } else {
                            format!("{text} [{identifier}]")
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("; ");
                results.push(TypeResult {
                    id: format!("{file}::unexpected error line {line}"),
                    outcome: "error",
                    message: detail,
                });
            }
        }
    }
    if let Some(errors) = report["errors"].as_array()
        && !errors.is_empty()
    {
        let text = errors
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join("\n");
        results.push(TypeResult {
            id: "types::phpstan".to_owned(),
            outcome: "error",
            message: text,
        });
    }
    (results, count)
}

fn collect(root: &Path, paths: &[String], found: &mut Vec<String>) -> Result<(), String> {
    fn walk(root: &Path, dir: &Path, found: &mut Vec<String>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if path.is_dir() {
                if name.starts_with('.') || name == "vendor" || name == "node_modules" {
                    continue;
                }
                walk(root, &path, found);
            } else if name.ends_with(".types.php") {
                found.push(slashed_relative(root, &path));
            }
        }
    }
    for configured in paths {
        let path = if Path::new(configured).is_absolute() {
            PathBuf::from(configured)
        } else {
            root.join(configured)
        };
        if path.is_file() {
            found.push(slashed_relative(root, &path));
        } else if path.is_dir() {
            walk(root, &path, found);
        } else {
            return Err(format!("typeTests path {configured} does not exist"));
        }
    }
    Ok(())
}

fn slashed_relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn assertion_name(line: &str) -> Option<String> {
    for name in [
        "assertType",
        "assertNativeType",
        "assertSuperType",
        "assertVariableCertainty",
    ] {
        if let Some(at) = line.find(name) {
            let after = line[at + name.len()..].trim_start();
            if after.starts_with('(') {
                return Some(name.to_owned());
            }
        }
    }
    None
}

fn type_error_identifier(comment: &str) -> Option<String> {
    let at = comment.find("crucible-type-error")?;
    let rest = comment[at + "crucible-type-error".len()..].trim_start();
    let ident: String = rest
        .chars()
        .take_while(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
        .collect();
    (!ident.is_empty()).then_some(ident)
}
