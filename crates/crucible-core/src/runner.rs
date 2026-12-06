use std::path::Path;

use anyhow::Result;

use crate::command::{CommandOutput, run};

pub fn cargo_test_list(root: &Path) -> Result<CommandOutput> {
    run(
        root,
        "cargo",
        &["test".to_string(), "--".to_string(), "--list".to_string()],
    )
}

pub fn cargo_test(root: &Path, packages: &[String], filter: Option<&str>) -> Result<CommandOutput> {
    let mut args = vec!["test".to_string(), "--no-fail-fast".to_string()];

    for package in packages {
        args.push("-p".to_string());
        args.push(package.clone());
    }

    if let Some(filter) = filter {
        args.push(filter.to_string());
    }

    run(root, "cargo", &args)
}

/// `changed` is the same ref Crucible selected with, so cpd filters its
/// findings to the same change instead of re-deriving the set.
pub fn cargo_cpd(root: &Path, changed: Option<&str>) -> Result<CommandOutput> {
    let mut args = vec![
        "cpd".to_string(),
        "--format".to_string(),
        "json".to_string(),
    ];

    if let Some(reference) = changed {
        args.push(format!("--changed={reference}"));
    }

    run(root, "cargo", &args)
}

pub fn cargo_fmt(root: &Path) -> Result<CommandOutput> {
    run(
        root,
        "cargo",
        &[
            "fmt".to_string(),
            "--all".to_string(),
            "--".to_string(),
            "--check".to_string(),
        ],
    )
}

pub fn cargo_clippy(root: &Path) -> Result<CommandOutput> {
    run(
        root,
        "cargo",
        &[
            "clippy".to_string(),
            "--workspace".to_string(),
            "--all-targets".to_string(),
            "--".to_string(),
            "-D".to_string(),
            "warnings".to_string(),
        ],
    )
}

/// The tail of a failed command's output, capped so a report stays readable.
pub fn failure_detail(output: &CommandOutput) -> String {
    let text = output.output();
    let lines = text.lines().collect::<Vec<_>>();
    let start = lines.len().saturating_sub(20);
    let tail = lines[start..].join("\n");

    if tail.trim().is_empty() {
        format!(
            "exit {}",
            output
                .exit_code
                .map(|code| code.to_string())
                .unwrap_or_else(|| "n/a".to_string())
        )
    } else {
        tail
    }
}
