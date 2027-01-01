//! PHPStan type tests written in Crucible Markdown (`*.crucible.md` with
//! `types` fences): every `assertType()`-family call and every line carrying
//! `// crucible-type-error <identifier>` inside a `types` fence is a test.
//! The fences compile to line-preserving PHP under the cache and one PHPStan
//! analysis decides them.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use crucible_php::Runner;
use serde_json::Value;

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
    cache_dir: &Path,
    paths: &[String],
    phpstan: Option<&str>,
    memory_limit: Option<&str>,
) -> (Vec<TypeResult>, usize) {
    let mut docs = Vec::new();
    if let Err(why) = collect(root, paths, &mut docs) {
        return (
            vec![TypeResult {
                id: "types::files".to_owned(),
                outcome: "error",
                message: why,
            }],
            0,
        );
    }
    docs.sort();
    docs.dedup();
    let compiled_root = cache_dir.join("type-tests");
    let _ = fs::create_dir_all(&compiled_root);
    let mut compiled_files: BTreeSet<String> = BTreeSet::new();
    let mut compiled_to_doc: BTreeMap<String, String> = BTreeMap::new();
    let mut compiled_args: Vec<String> = Vec::new();
    let mut expected = Vec::new();
    let mut file_results = Vec::new();
    let mut type_files = 0usize;
    for doc in &docs {
        let text = fs::read_to_string(root.join(doc)).unwrap_or_default();
        let Some((php_code, entries)) = compile_doc(&text) else {
            continue;
        };
        type_files += 1;
        if entries.is_empty() {
            file_results.push(TypeResult {
                id: format!("{doc}::no type assertions"),
                outcome: "error",
                message: "a type test document with no assertion tests nothing".to_owned(),
            });
        }
        for (line, kind) in entries {
            expected.push(Expected {
                file: doc.clone(),
                line,
                kind,
            });
        }
        let compiled_name = format!("{}.php", crate::cache::sha256::hex(doc.as_bytes()));
        compiled_files.insert(compiled_name.clone());
        let compiled_path = compiled_root.join(&compiled_name);
        let compiled_rel = compiled_path
            .strip_prefix(root)
            .unwrap_or(&compiled_path)
            .to_string_lossy()
            .replace('\\', "/");
        if let Some(parent) = compiled_path.parent()
            && fs::create_dir_all(parent).is_err()
        {
            return (
                vec![TypeResult {
                    id: "types::files".to_owned(),
                    outcome: "error",
                    message: format!("cannot create {}", parent.display()),
                }],
                0,
            );
        }
        let unchanged =
            fs::read_to_string(&compiled_path).is_ok_and(|existing| existing == php_code);
        if !unchanged && let Err(error) = crate::cache::replace(&compiled_path, &php_code) {
            return (
                vec![TypeResult {
                    id: format!("{doc}::compile error"),
                    outcome: "error",
                    message: format!("{}: {error}", compiled_path.display()),
                }],
                0,
            );
        }
        compiled_to_doc.insert(compiled_rel.clone(), doc.clone());
        compiled_args.push(compiled_path.display().to_string());
    }
    if type_files == 0 {
        return (Vec::new(), 0);
    }
    // Remove compiled files of documents that no longer exist, keeping the
    // rest untouched so PHPStan's own cache sees stable mtimes.
    if let Ok(entries) = fs::read_dir(&compiled_root) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.ends_with(".php") && !compiled_files.contains(&name) {
                let _ = fs::remove_file(entry.path());
            }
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
            type_files,
        );
    }
    let wrapper = cache_dir.join("phpstan-types.neon");
    let user_config = phpstan.unwrap_or("phpstan.neon");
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
    let unchanged = fs::read_to_string(&wrapper).is_ok_and(|existing| existing == includes);
    if !unchanged && let Err(error) = crate::cache::replace(&wrapper, &includes) {
        return (
            vec![TypeResult {
                id: "types::phpstan".to_owned(),
                outcome: "error",
                message: format!("{}: {error}", wrapper.display()),
            }],
            type_files,
        );
    }
    let output = crate::checks::phpstan_command(php, root, &wrapper, memory_limit, runner)
        .args(&compiled_args)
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
                type_files,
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
            type_files,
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
        let doc = compiled_to_doc.get(&relative).cloned().unwrap_or(relative);
        for message in entry["messages"].as_array().into_iter().flatten() {
            let line = message["line"].as_u64().unwrap_or(0);
            let text = message["message"].as_str().unwrap_or_default().to_owned();
            let identifier = message["identifier"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            findings
                .entry(doc.clone())
                .or_default()
                .entry(line)
                .or_default()
                .push((identifier, text));
        }
    }
    let mut results = file_results;
    let mut docs_with_expected: BTreeSet<String> = BTreeSet::new();
    for item in &expected {
        docs_with_expected.insert(item.file.clone());
    }
    for doc in &docs {
        if !docs_with_expected.contains(doc) && !findings.contains_key(doc) {
            continue;
        }
        let file_findings = findings.get(doc);
        let mut handled_lines: BTreeSet<u64> = BTreeSet::new();
        for item in expected.iter().filter(|item| &item.file == doc) {
            handled_lines.insert(item.line);
            let at_line = file_findings
                .and_then(|map| map.get(&item.line))
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let (id, outcome, message) = match &item.kind {
                ExpectedKind::Assertion(name) => {
                    let id = format!("{doc}::{name} line {}", item.line);
                    if at_line.is_empty() {
                        (id, "pass", String::new())
                    } else {
                        (id, "fail", format_findings(at_line))
                    }
                }
                ExpectedKind::TypeError(wanted) => {
                    let id = format!("{doc}::type-error {wanted} line {}", item.line);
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
                results.push(TypeResult {
                    id: format!("{doc}::unexpected error line {line}"),
                    outcome: "error",
                    message: format_findings(at_line),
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
    (results, type_files)
}

fn format_findings(findings: &[(String, String)]) -> String {
    findings
        .iter()
        .map(|(identifier, text)| {
            if identifier.is_empty() {
                text.clone()
            } else {
                format!("{text} [{identifier}]")
            }
        })
        .collect::<Vec<_>>()
        .join("; ")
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
            } else if name.ends_with(".crucible.md") {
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
            if configured.ends_with(".crucible.md") {
                found.push(slashed_relative(root, &path));
            }
        } else if path.is_dir() {
            walk(root, &path, found);
        } else {
            return Err(format!("type-test path {configured} does not exist"));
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

/// Compile a document's `types` fences to line-preserving PHP and collect the
/// assertions and expected type-error lines inside them. None when the
/// document has no `types` fence.
fn compile_doc(markdown: &str) -> Option<(String, Vec<(u64, ExpectedKind)>)> {
    let normalized: Cow<'_, str> = if markdown.contains("\r\n") {
        Cow::Owned(markdown.replace("\r\n", "\n"))
    } else {
        Cow::Borrowed(markdown)
    };
    let lines: Vec<&str> = normalized.lines().collect();
    let all = crucible_rules::frontmatter::fences(markdown);
    let types: Vec<_> = all
        .iter()
        .filter(|fence| fence.language == "types")
        .collect();
    if types.is_empty() {
        return None;
    }
    let mut out: Vec<String> = vec![String::new(); lines.len()];
    let mut entries = Vec::new();
    for fence in types {
        for index in fence.start..fence.end.min(lines.len()) {
            let line = lines[index];
            let strip = fence
                .indent
                .min(line.len() - line.trim_start_matches(' ').len());
            let code = &line[strip..];
            out[index] = code.to_owned();
            let trimmed = code.trim_start();
            if trimmed.starts_with("//")
                || trimmed.starts_with('*')
                || trimmed.starts_with("/*")
                || code.trim().is_empty()
            {
                continue;
            }
            if let Some(comment) = code.find("//").map(|at| &code[at + 2..])
                && let Some(id) = type_error_identifier(comment)
            {
                entries.push((index as u64 + 1, ExpectedKind::TypeError(id)));
                continue;
            }
            if let Some(name) = assertion_name(code) {
                entries.push((index as u64 + 1, ExpectedKind::Assertion(name)));
            }
        }
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out[0] = "<?php".to_owned();
    Some((out.join("\n"), entries))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_fences_compile_with_markdown_line_numbers() {
        let markdown = "# Types\n\n```types\nassertType('int', 1);\n$x = 1; // crucible-type-error foo.bar\n```\n\n```js\nnotTypes();\n```\n";
        let (php, entries) = compile_doc(markdown).expect("types fence");
        assert!(php.starts_with("<?php\n\n\nassertType('int', 1);\n"));
        assert!(php.contains("$x = 1; // crucible-type-error foo.bar"));
        assert_eq!(2, entries.len());
        assert_eq!(4, entries[0].0);
        assert!(matches!(entries[0].1, ExpectedKind::Assertion(_)));
        assert_eq!(5, entries[1].0);
        assert!(matches!(&entries[1].1, ExpectedKind::TypeError(id) if id == "foo.bar"));
        assert!(compile_doc("# No types\n\n```php\nit('x', fn () => null);\n```\n").is_none());
    }
}
