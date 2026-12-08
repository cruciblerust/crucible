//! Project and toolchain diagnostics for `--doctor`.
//!
//! Required checks that fail are errors; missing optional tools are skipped,
//! because the runner can still work without them (`--check cpd` itself will
//! say what is missing).

use std::path::Path;
use std::time::Instant;

use serde_json::Value;

use crate::command::{CommandOutput, run};
use crate::report::Step;
use crate::runner::failure_detail;

pub fn diagnose(root: &Path) -> Vec<Step> {
    let mut steps = Vec::new();

    steps.push(required(root, "cargo", &["--version"]));
    steps.push(optional_program(
        root,
        "git",
        "git",
        &["--version"],
        "--changed will run the whole workspace",
    ));
    steps.push(metadata(root));

    for (tool, reason) in [
        (
            "nextest",
            "--executor nextest will fail; auto falls back to cargo",
        ),
        ("cpd", "--check cpd will fail"),
        ("fmt", "--check fmt will fail"),
        ("clippy", "--check clippy will fail"),
        ("llvm-cov", "--check coverage will fail"),
        ("mutants", "--check mutants will fail"),
    ] {
        steps.push(optional(root, tool, &[tool, "--version"], reason));
    }

    steps
}

fn required(root: &Path, name: &str, args: &[&str]) -> Step {
    probe(root, name, "cargo", args, |result| match result {
        Ok(output) => Step::failed(
            name.to_string(),
            output.exit_code,
            failure_detail(&output),
            0,
        ),
        Err(error) => Step::error(name.to_string(), error.to_string(), 0),
    })
}

fn optional(root: &Path, name: &str, args: &[&str], reason: &str) -> Step {
    optional_program(root, name, "cargo", args, reason)
}

fn optional_program(root: &Path, name: &str, program: &str, args: &[&str], reason: &str) -> Step {
    probe(root, name, program, args, |_| {
        Step::skipped(name.to_string(), format!("not available; {reason}"), 0)
    })
}

/// `program args`: passed with the version it prints, or what `otherwise`
/// makes of a failure, timed either way.
fn probe(
    root: &Path,
    name: &str,
    program: &str,
    args: &[&str],
    otherwise: impl FnOnce(anyhow::Result<CommandOutput>) -> Step,
) -> Step {
    let started = Instant::now();
    let args = args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>();

    let mut step = match run(root, program, &args) {
        Ok(output) if output.success() => {
            let mut step = Step::passed(name.to_string(), output.exit_code, 0);
            step.detail = version_detail(&output);
            step
        }
        result => otherwise(result),
    };
    step.duration_ms = started.elapsed().as_millis();
    step
}

fn metadata(root: &Path) -> Step {
    let started = Instant::now();
    let args = [
        "metadata".to_string(),
        "--no-deps".to_string(),
        "--format-version".to_string(),
        "1".to_string(),
    ];

    match run(root, "cargo", &args) {
        Ok(output) if output.success() => match serde_json::from_str::<Value>(&output.stdout) {
            Ok(value) => {
                let count = value["packages"].as_array().map(Vec::len).unwrap_or(0);
                let mut step =
                    Step::passed("metadata", output.exit_code, started.elapsed().as_millis());
                step.detail = Some(format!("{count} package(s)"));
                step
            }
            Err(_) => Step::failed(
                "metadata",
                output.exit_code,
                "cargo metadata output was not JSON",
                started.elapsed().as_millis(),
            ),
        },
        Ok(output) => Step::failed(
            "metadata",
            output.exit_code,
            failure_detail(&output),
            started.elapsed().as_millis(),
        ),
        Err(error) => Step::error("metadata", error.to_string(), started.elapsed().as_millis()),
    }
}

fn version_detail(output: &CommandOutput) -> Option<String> {
    output
        .stdout
        .lines()
        .chain(output.stderr.lines())
        .find(|line| !line.trim().is_empty())
        .map(|line| line.trim().to_string())
}

#[cfg(test)]
mod tests {

    use tempfile::tempdir;

    use super::*;

    #[test]
    fn a_valid_project_reports_cargo_and_metadata() {
        let directory = tempdir().expect("tempdir");
        let root = directory.path();
        crate::fixtures::package(root, "", "pub fn one() -> i32 { 1 }\n");

        let steps = diagnose(root);
        let cargo = steps
            .iter()
            .find(|step| step.name == "cargo")
            .expect("cargo");
        let metadata = steps
            .iter()
            .find(|step| step.name == "metadata")
            .expect("metadata");

        assert_eq!(crate::report::Outcome::Passed, cargo.outcome);
        assert_eq!(crate::report::Outcome::Passed, metadata.outcome);
        assert!(metadata.detail.as_deref().unwrap_or("").contains("package"));
    }
}
