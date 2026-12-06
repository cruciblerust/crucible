use std::path::Path;
use std::time::Instant;

use anyhow::Result;
use clap::{Parser, ValueEnum};
use crucible_core::{
    CommandOutput, Format, Report, Step, cargo_clippy, cargo_cpd, cargo_fmt, cargo_test,
    cargo_test_list, changed_files_since, clear_last_failed, cpd_summary, failure_detail,
    last_failed_packages, packages_for, record_last_failed,
};

#[derive(Debug, Parser)]
#[command(
    name = "cargo-crucible",
    bin_name = "cargo crucible",
    version,
    about = "One agent-first loop over the real Rust test harness"
)]
struct Cli {
    /// Output format.
    #[arg(long, value_enum, default_value_t = OutputFormat::Human)]
    format: OutputFormat,

    /// Select the packages touched since HEAD, or since REF with --changed=REF.
    /// --dirty is the working-tree spelling.
    #[arg(
        long,
        visible_alias = "dirty",
        value_name = "REF",
        num_args = 0..=1,
        default_missing_value = "HEAD",
        require_equals = true,
        conflicts_with_all = ["related", "last_failed"]
    )]
    changed: Option<String>,

    /// Select the packages containing these files; repeat or comma-separate.
    #[arg(
        long,
        value_name = "FILE",
        value_delimiter = ',',
        conflicts_with_all = ["changed", "last_failed"]
    )]
    related: Vec<String>,

    /// Select the packages that failed or errored in the last recorded run.
    #[arg(long, conflicts_with_all = ["changed", "related"])]
    last_failed: bool,

    /// Run checks after the tests; repeat or comma-separate. Supported: cpd, fmt, clippy.
    #[arg(long = "check", value_delimiter = ',')]
    checks: Vec<String>,

    /// List tests instead of running them.
    #[arg(long)]
    list: bool,

    /// A test-name filter, passed to cargo test.
    #[arg(value_name = "FILTER")]
    filter: Option<String>,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum OutputFormat {
    Human,
    Agent,
    Json,
    Markdown,
    Junit,
    Sarif,
    Ndjson,
}

impl From<OutputFormat> for Format {
    fn from(format: OutputFormat) -> Self {
        match format {
            OutputFormat::Human => Format::Human,
            OutputFormat::Agent => Format::Agent,
            OutputFormat::Json => Format::Json,
            OutputFormat::Markdown => Format::Markdown,
            OutputFormat::Junit => Format::Junit,
            OutputFormat::Sarif => Format::Sarif,
            OutputFormat::Ndjson => Format::Ndjson,
        }
    }
}

fn main() {
    if let Err(error) = run() {
        eprintln!("crucible: {error:#}");
        std::process::exit(2);
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse_from(normalize_args(std::env::args().collect()));
    let root = std::env::current_dir()?;
    let format = Format::from(cli.format);

    let mut report = Report::new("cargo crucible");

    if let Some(reference) = &cli.changed {
        let files = changed_files_since(&root, reference)?;
        report.packages = packages_for(&root, &files)?;
        report.changed = files;
        report.selection = Some(selection_label(
            format!("changed since {reference}"),
            &report.packages,
        ));
    } else if !cli.related.is_empty() {
        let files = cli
            .related
            .iter()
            .map(|file| file.strip_prefix("./").unwrap_or(file).to_string())
            .collect::<Vec<_>>();
        report.packages = packages_for(&root, &files)?;
        report.selection = Some(selection_label("related files", &report.packages));
        report.related = files;
    } else if cli.last_failed {
        let packages = last_failed_packages(&root);
        let source = if packages.is_empty() {
            "last failed (no packages recorded)"
        } else {
            "last failed"
        };
        report.selection = Some(selection_label(source, &packages));
        report.packages = packages;
    }

    if cli.list {
        let output = cargo_test_list(&root)?;

        if !output.success() {
            let step = Step::failed("list", output.exit_code, failure_detail(&output), 0);
            let mut report = Report::new("cargo crucible --list");
            report.steps.push(step);
            print!("{}", report.render(format));
            std::process::exit(report.exit_code());
        }

        let tests = test_names(&output.stdout);

        match format {
            Format::Human => {
                for test in &tests {
                    println!("{test}");
                }
            }
            Format::Agent => {
                for test in &tests {
                    println!("TEST name={}", escape(test));
                }
                println!("SUMMARY status=passed tests={}", tests.len());
            }
            Format::Json => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({ "tests": tests }))?
                );
            }
            other => {
                anyhow::bail!(
                    "`--list` supports --format human, agent or json, not `{}`",
                    other.name()
                );
            }
        }

        return Ok(());
    }

    let started = Instant::now();
    match cargo_test(&root, &report.packages, cli.filter.as_deref()) {
        Ok(output) => {
            let duration = started.elapsed().as_millis();
            report.steps.push(if output.success() {
                Step::passed("tests", output.exit_code, duration)
            } else {
                Step::failed("tests", output.exit_code, failure_detail(&output), duration)
            });
        }
        Err(error) => {
            report.steps.push(Step::error(
                "tests",
                error.to_string(),
                started.elapsed().as_millis(),
            ));
        }
    }

    for check in &cli.checks {
        let started = Instant::now();

        match check.as_str() {
            "cpd" | "fmt" | "clippy" => match run_check(&root, check, cli.changed.as_deref()) {
                Ok(output) => {
                    let duration = started.elapsed().as_millis();
                    let summary = if check == "cpd" {
                        cpd_summary(&output.stdout)
                    } else {
                        None
                    };

                    if output.success() {
                        let mut step = Step::passed(check.clone(), output.exit_code, duration);
                        step.detail = summary;
                        report.steps.push(step);
                    } else {
                        report.steps.push(Step::failed(
                            check.clone(),
                            output.exit_code,
                            summary.unwrap_or_else(|| failure_detail(&output)),
                            duration,
                        ));
                    }
                }
                Err(error) => report.steps.push(Step::error(
                    check.clone(),
                    error.to_string(),
                    started.elapsed().as_millis(),
                )),
            },
            other => report.steps.push(Step::error(
                format!("check:{other}"),
                format!("unknown check `{other}`; supported: cpd, fmt, clippy"),
                started.elapsed().as_millis(),
            )),
        }
    }

    if let Err(error) = update_last_failed(&root, &report) {
        eprintln!("crucible: could not record last-failed state: {error}");
    }

    print!("{}", report.render(format));
    std::process::exit(report.exit_code());
}

fn selection_label(source: impl Into<String>, packages: &[String]) -> String {
    let source = source.into();

    if packages.is_empty() {
        format!("{source}; whole workspace")
    } else {
        source
    }
}

fn update_last_failed(root: &Path, report: &Report) -> Result<()> {
    if report.exit_code() == 0 {
        clear_last_failed(root)
    } else {
        record_last_failed(root, &report.packages)
    }
}

fn run_check(root: &Path, check: &str, changed: Option<&str>) -> Result<CommandOutput> {
    match check {
        "cpd" => cargo_cpd(root, changed),
        "fmt" => cargo_fmt(root),
        "clippy" => cargo_clippy(root),
        other => anyhow::bail!("unknown check `{other}`; supported: cpd, fmt, clippy"),
    }
}

/// Cargo invokes `cargo-crucible crucible ...`; a direct invocation does not.
fn normalize_args(mut args: Vec<String>) -> Vec<String> {
    if args.get(1).map(String::as_str) == Some("crucible") {
        args.remove(1);
    }

    args
}

/// `path: test_name: test` and `module::test_name: test` lines from
/// `cargo test -- --list`.
fn test_names(listing: &str) -> Vec<String> {
    let mut tests = Vec::new();

    for line in listing.lines() {
        let Some(rest) = line.strip_suffix(": test") else {
            continue;
        };

        let name = rest.rsplit_once(": ").map(|(_, name)| name).unwrap_or(rest);

        tests.push(name.to_string());
    }

    tests
}

fn escape(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('"', "\\\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cargo_strips_the_subcommand_name_once() {
        let args = vec![
            "cargo-crucible".to_string(),
            "crucible".to_string(),
            "crucible".to_string(),
            "--changed".to_string(),
        ];

        assert_eq!(
            vec!["cargo-crucible", "crucible", "--changed"],
            normalize_args(args)
        );
    }

    #[test]
    fn test_names_reads_the_cargo_listing() {
        let listing = "\
tests/cart.rs: cart::adds: test
tests/cart.rs: cart::removes: test
src/lib.rs: unit::works: test
tests::agent_escapes_a_test_name: test

2 tests, 0 benchmarks
";

        assert_eq!(
            vec![
                "cart::adds",
                "cart::removes",
                "unit::works",
                "tests::agent_escapes_a_test_name"
            ],
            test_names(listing)
        );
    }

    #[test]
    fn agent_escapes_a_test_name() {
        assert_eq!("a\\\"b", escape("a\"b"));
    }

    #[test]
    fn changed_accepts_the_working_tree_or_a_ref() {
        let working = Cli::try_parse_from(["cargo-crucible", "--changed"]).expect("changed");
        assert_eq!(Some("HEAD".to_string()), working.changed);

        let ref_selection = Cli::try_parse_from(["cargo-crucible", "--changed=main"]).expect("ref");
        assert_eq!(Some("main".to_string()), ref_selection.changed);

        let dirty = Cli::try_parse_from(["cargo-crucible", "--dirty"]).expect("dirty");
        assert_eq!(Some("HEAD".to_string()), dirty.changed);
    }

    #[test]
    fn related_and_last_failed_select_without_changed() {
        let related = Cli::try_parse_from([
            "cargo-crucible",
            "--related",
            "src/lib.rs,crates/a/src/lib.rs",
        ])
        .expect("related");
        assert_eq!(
            vec!["src/lib.rs".to_string(), "crates/a/src/lib.rs".to_string()],
            related.related
        );

        let last_failed =
            Cli::try_parse_from(["cargo-crucible", "--last-failed"]).expect("last failed");
        assert!(last_failed.last_failed);

        assert!(
            Cli::try_parse_from(["cargo-crucible", "--changed", "--related", "src/lib.rs"])
                .is_err()
        );
    }
}
