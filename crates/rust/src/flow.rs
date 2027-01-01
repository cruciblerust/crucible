//! Coverage, check and configured-check steps for a run.

use super::*;

pub(super) fn update_last_failed(root: &Path, config: &Config, report: &Report) -> Result<()> {
    let _ = root;
    if report.exit_code() == 0 {
        clear_last_failed(config.cache_directory())
    } else {
        record_last_failed(config.cache_directory(), &report.packages)
    }
}

/// The checks with coverage added when asked for (D-035).
/// Mutants ask for it too and run after it: their score leaves out the lines
/// no test ran, which only coverage knows.
pub(super) fn with_coverage(mut checks: Vec<String>, asked: bool) -> Vec<String> {
    let mutants = checks.iter().position(|check| check == "mutants");
    let coverage = checks.iter().position(|check| check == "coverage");

    match (mutants, coverage) {
        (Some(mutants), Some(coverage)) if coverage > mutants => {
            let coverage = checks.remove(coverage);
            checks.insert(mutants, coverage);
        }
        (Some(mutants), None) => checks.insert(mutants, "coverage".to_string()),
        (None, None) if asked => checks.push("coverage".to_string()),
        _ => {}
    }

    checks
}

/// A floor or a coverage report asks for the measurement it is about (D-035).
pub(super) fn wants_coverage(cli: &Cli) -> bool {
    cli.min.is_some()
        || cli.coverage_branch
        || cli.coverage_condition
        || cli.path_coverage
        || !coverage_reports(cli).is_empty()
        || !clover_reports(cli).is_empty()
}

/// A coverage document Crucible writes itself from llvm-cov's lines.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Document {
    Clover,
    OpenClover,
    Crap4j,
    /// A directory: `index.xml` and a document per source file (D-051).
    Xml,
}

/// The coverage documents Crucible writes itself (D-039, D-040).
pub(super) fn clover_reports(cli: &Cli) -> Vec<(PathBuf, Document)> {
    [
        (&cli.coverage_clover, Document::Clover),
        (&cli.coverage_openclover, Document::OpenClover),
        (&cli.coverage_crap4j, Document::Crap4j),
        (&cli.coverage_xml, Document::Xml),
    ]
    .into_iter()
    .filter_map(|(path, document)| Some((path.clone()?, document)))
    .collect()
}

/// The `cargo llvm-cov report` arguments for each requested report file (D-035).
pub(super) fn coverage_reports(cli: &Cli) -> Vec<Vec<String>> {
    [
        (&cli.coverage_cobertura, "--cobertura", "--output-path"),
        (&cli.coverage_html, "--html", "--output-dir"),
        (&cli.coverage_text, "--text", "--output-path"),
        (&cli.coverage_lcov, "--lcov", "--output-path"),
    ]
    .into_iter()
    .filter_map(|(path, format, target)| {
        let path = path.as_ref()?;
        Some(vec![
            format.to_string(),
            target.to_string(),
            path.display().to_string(),
        ])
    })
    .collect()
}

/// llvm-cov's Cobertura stamps the run's time and its HTML pages say when they
/// were created, and llvm-cov ignores SOURCE_DATE_EPOCH: the Cobertura gets the
/// source's date and the HTML loses the heading, as PHP's HTML has none (D-041).
pub(super) fn undate_llvm_cov(root: &Path, report: &[String]) -> Result<()> {
    let (Some(format), Some(path)) = (report.first(), report.last()) else {
        return Ok(());
    };
    let path = root.join(path);

    match format.as_str() {
        "--cobertura" => {
            let xml = std::fs::read_to_string(&path)?;
            let stamp = reproducible::stamp(true, reproducible::source_date_epoch(), 0);
            std::fs::write(&path, reproducible::restamp_cobertura(&xml, stamp))?;
        }
        "--html" => {
            let mut directories = vec![path];
            while let Some(directory) = directories.pop() {
                for entry in std::fs::read_dir(&directory)? {
                    let entry = entry?.path();
                    if entry.is_dir() {
                        directories.push(entry);
                    } else if entry
                        .extension()
                        .is_some_and(|extension| extension == "html")
                    {
                        let html = std::fs::read_to_string(&entry)?;
                        std::fs::write(&entry, reproducible::undate_html(&html))?;
                    }
                }
            }
        }
        _ => {}
    }

    Ok(())
}

/// The report files a coverage run writes: llvm-cov's own, and Crucible's Clover.
pub(super) struct CoverageReports {
    pub(super) llvm_cov: Vec<Vec<String>>,
    pub(super) clover: Vec<(PathBuf, Document)>,
    /// `--reproducible`: the documents carry the source's date (D-041).
    pub(super) reproducible: bool,
    /// `--path-coverage`: the instrumented copy's run follows (D-060).
    pub(super) paths: bool,
}

/// Write Crucible's own coverage documents from the last instrumented run
/// (D-039, D-040).
pub(super) fn write_clover(
    root: &Path,
    lcov: &str,
    clover: &[(PathBuf, Document)],
    reproducible: bool,
) -> Result<()> {
    let canonical = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let packages = selection::package_directories(&canonical)?;
    let files = clover::from_lcov(lcov, &canonical, &packages);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0);
    let timestamp = reproducible::stamp(reproducible, reproducible::source_date_epoch(), now);

    for (path, document) in clover {
        let path = root.join(path);
        if *document == Document::Xml {
            let version = |program: &str, args: &[&str]| {
                command::run(
                    root,
                    program,
                    &args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>(),
                )
                .ok()
                .filter(CommandOutput::success)
                .and_then(|output| output.stdout.split_whitespace().nth(1).map(str::to_string))
                .unwrap_or_else(|| "unknown".to_string())
            };
            let build = coverage_xml::Build {
                time: timestamp,
                crucible: env!("CARGO_PKG_VERSION"),
                runtime: &version("rustc", &["--version"]),
                driver: &version("cargo", &["llvm-cov", "--version"]),
            };
            std::fs::create_dir_all(&path)
                .with_context(|| format!("could not create {}", path.display()))?;
            for (name, text) in
                coverage_xml::write(&files, &canonical.display().to_string(), &build)
            {
                std::fs::write(path.join(name), text)?;
            }
            continue;
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = match document {
            Document::Clover => clover::write(&files, timestamp, false),
            Document::OpenClover => clover::write(&files, timestamp, true),
            Document::Crap4j => clover::write_crap4j(&files, timestamp),
            Document::Xml => continue,
        };
        std::fs::write(&path, text)?;
    }

    Ok(())
}

/// The coverage step: one instrumented run, then llvm-cov's own line totals,
/// judged against `--min` as printed (D-035).
pub(super) fn coverage_step(
    root: &Path,
    mode: &CoverageMode,
    min: Option<f64>,
    reports: &CoverageReports,
    started: Instant,
) -> Step {
    let elapsed = || started.elapsed().as_millis();

    let run = match cargo_llvm_cov(root, mode) {
        Ok(output) => output,
        Err(error) => return Step::error("coverage", error.to_string(), elapsed()),
    };

    if !run.success() {
        if tool_missing(&run, "llvm-cov") {
            let (subcommand, install) = check_tool("coverage").expect("coverage has a tool");
            return Step::missing("coverage", missing_tool(subcommand, install));
        }
        return Step::failed("coverage", run.exit_code, failure_detail(&run), elapsed());
    }

    let summary = match cargo_llvm_cov_report(root, mode, &["--json", "--summary-only"]) {
        Ok(output) => output,
        Err(error) => return Step::error("coverage", error.to_string(), elapsed()),
    };

    // A scope with no executable line has no coverage data: llvm-cov exits 1.
    if !summary.success() {
        return Step::failed(
            "coverage",
            summary.exit_code,
            failure_detail(&summary),
            elapsed(),
        );
    }

    // A line counts once, as in PHP: llvm-cov's summary counts a line
    // shared by a function and its closure twice; LCOV's records do not (D-035).
    let lcov = match cargo_llvm_cov_report(root, mode, &["--lcov"]) {
        Ok(output) if output.success() => output.stdout,
        Ok(output) => {
            return Step::failed(
                "coverage",
                output.exit_code,
                failure_detail(&output),
                elapsed(),
            );
        }
        Err(error) => return Step::error("coverage", error.to_string(), elapsed()),
    };

    let Some(lines) = coverage::lcov_lines(&lcov) else {
        return Step::failed(
            "coverage",
            summary.exit_code,
            "could not read cargo llvm-cov's LCOV",
            elapsed(),
        );
    };

    // Every report file comes from the same instrumented run.
    for report in &reports.llvm_cov {
        if let Some(path) = report.last().map(PathBuf::from)
            && let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
            && let Err(error) = std::fs::create_dir_all(parent)
        {
            return Step::error("coverage", error.to_string(), elapsed());
        }

        let args: Vec<&str> = report.iter().map(String::as_str).collect();

        match cargo_llvm_cov_report(root, mode, &args) {
            Ok(output) if output.success() => {
                if reports.reproducible
                    && let Err(error) = undate_llvm_cov(root, report)
                {
                    return Step::error("coverage", error.to_string(), elapsed());
                }
            }
            Ok(output) => {
                return Step::failed(
                    "coverage",
                    output.exit_code,
                    failure_detail(&output),
                    elapsed(),
                );
            }
            Err(error) => return Step::error("coverage", error.to_string(), elapsed()),
        }
    }

    if !reports.clover.is_empty()
        && let Err(error) = write_clover(root, &lcov, &reports.clover, reports.reproducible)
    {
        return Step::error("coverage", error.to_string(), elapsed());
    }

    // Paths come from a run of their own, on an instrumented copy (D-060).
    let paths = if reports.paths {
        match paths::measure(root, &lcov) {
            Ok(totals) => Some(totals.lines()),
            Err(error) => {
                return Step::error("coverage", format!("path coverage: {error:#}"), elapsed());
            }
        }
    } else {
        None
    };

    let parts = (mode.branch || mode.condition)
        .then(|| coverage::branches(&summary.stdout))
        .flatten();
    let detail = if mode.condition {
        coverage::condition_detail(lines, parts, paths, min)
    } else {
        coverage::detail(lines, parts, paths, min)
    };

    if min.is_some_and(|min| coverage::below(lines, min)) {
        return Step::failed("coverage", summary.exit_code, detail, elapsed());
    }

    let mut step = Step::passed("coverage", summary.exit_code, elapsed());
    step.detail = Some(detail);
    step
}

/// Line hits of the last instrumented run; `None` when llvm-cov has none.
pub(super) fn coverage_line_hits(root: &Path, mode: &CoverageMode) -> Option<coverage::LineHits> {
    let output = cargo_llvm_cov_report(root, mode, &["--lcov"]).ok()?;

    if !output.success() {
        return None;
    }

    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    Some(coverage::line_hits(&output.stdout, &root))
}

/// The mutation score of this run's `mutants.out/outcomes.json`; a file left
/// by an earlier run is not read (D-035).
pub(super) fn mutants_score(
    root: &Path,
    config: &Config,
    since: std::time::SystemTime,
    hits: Option<&coverage::LineHits>,
) -> Option<coverage::MutationScore> {
    let path = root.join("mutants.out/outcomes.json");
    let written = std::fs::metadata(&path)
        .and_then(|meta| meta.modified())
        .ok()?;

    if written < since {
        return None;
    }

    let current = std::fs::read_to_string(path).ok()?;
    let previous = mutants::previous(config.cache_directory());
    coverage::mutation_score(&current, previous.as_deref(), hits)
}

pub(super) fn run_check(
    root: &Path,
    config: &Config,
    check: &str,
    changed: Option<&str>,
    packages: &[String],
) -> Result<CommandOutput> {
    match check {
        "cpd" => cargo_cpd(root, changed),
        "fmt" => cargo_fmt(root),
        "clippy" => cargo_clippy(root),
        "mutants" => {
            let cache = config.cache_directory();
            if let Some(reference) = changed {
                let path = cache.join("changed.diff");
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(&path, selection::changed_diff(root, reference)?)?;
            }
            let diff = changed.map(|_| cache.join("changed.diff"));
            let iterate = mutants::prepare(root, cache, diff.as_deref());
            cargo_mutants(root, diff.as_deref(), iterate)
        }
        "typecheck" => cargo_check(root, packages),
        other => anyhow::bail!(
            "unknown check `{other}`; supported: cpd, fmt, clippy, coverage, mutants, typecheck"
        ),
    }
}

/// The executor, or the `missing` step when the one asked for is not installed (D-037).
pub(super) fn resolve_executor(
    root: &Path,
    choice: ExecutorChoice,
) -> std::result::Result<Executor, Step> {
    match choice {
        ExecutorChoice::Cargo => Ok(Executor::Cargo),
        ExecutorChoice::Nextest => {
            if nextest_available(root) {
                Ok(Executor::Nextest)
            } else {
                Err(Step::missing(
                    "nextest",
                    format!(
                        "{}, or use --executor cargo",
                        missing_tool("nextest", "cargo install cargo-nextest --locked")
                    ),
                ))
            }
        }
        ExecutorChoice::Auto => {
            if nextest_available(root) {
                Ok(Executor::Nextest)
            } else {
                Ok(Executor::Cargo)
            }
        }
    }
}
