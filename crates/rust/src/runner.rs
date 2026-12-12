use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::command::{CommandOutput, run, run_with_env};

pub fn cargo_test_list(root: &Path) -> Result<CommandOutput> {
    run(
        root,
        "cargo",
        &["test".to_string(), "--".to_string(), "--list".to_string()],
    )
}

/// Test-runner options shared by cargo, nextest and the doctest step.
#[derive(Debug, Clone, Copy, Default)]
pub struct TestOptions<'a> {
    pub filter: Option<&'a str>,
    /// Names to leave out, each passed as libtest's `--skip` (D-032).
    pub skip: &'a [String],
    /// Stop at the first failure, at the runner's granularity (D-033).
    pub stop_on_failure: bool,
    pub retries: Option<u32>,
    pub shard: Option<(u32, u32)>,
    pub test_threads: Option<u32>,
    pub jobs: Option<u32>,
    /// The one target a selection by id runs (D-045).
    pub target: Option<&'a crate::catalog::Target>,
    /// The tests a selection by id runs in `target`, in place of the filter.
    pub names: &'a [String],
}

/// Cargo's flag for a target (D-045).
pub fn target_args(target: Option<&crate::catalog::Target>) -> Vec<String> {
    use crate::catalog::Target;

    let named = |flag: &str, name: &str| vec![flag.to_string(), name.to_string()];
    match target {
        None | Some(Target::Markdown) | Some(Target::Runner(_)) => Vec::new(),
        Some(Target::Lib) => vec!["--lib".to_string()],
        Some(Target::Doc) => vec!["--doc".to_string()],
        Some(Target::Bin(name)) => named("--bin", name),
        Some(Target::Test(name)) => named("--test", name),
        Some(Target::Example(name)) => named("--example", name),
        Some(Target::Bench(name)) => named("--bench", name),
    }
}

/// The tests a selection by id names, as libtest takes them: exact names,
/// or rustdoc's whole names as filters, which `--exact` does not match.
fn selected_names(options: TestOptions<'_>) -> Vec<String> {
    use crate::catalog::Target;

    let mut args = Vec::new();
    if !matches!(options.target, Some(Target::Doc | Target::Markdown)) {
        args.push("--exact".to_string());
    }
    args.extend(options.names.iter().cloned());
    args
}

pub fn cargo_test_args(packages: &[String], options: TestOptions<'_>) -> Vec<String> {
    let mut args = vec!["test".to_string()];

    // Every selected test binary runs unless the run stops at a failure (D-033).
    if !options.stop_on_failure {
        args.push("--no-fail-fast".to_string());
    }

    if let Some(jobs) = options.jobs {
        args.push("--jobs".to_string());
        args.push(jobs.to_string());
    }

    for package in packages {
        args.push("-p".to_string());
        args.push(package.clone());
    }

    args.extend(target_args(options.target));
    args.extend(libtest_args(options));
    args
}

/// What cargo passes to libtest after `--`: the filter, the exclusions
/// (D-032), then the thread count (D-027). The filter goes after `--`
/// because cargo 1.100 runs no doctests for a filter before it.
fn libtest_args(options: TestOptions<'_>) -> Vec<String> {
    let mut args: Vec<String> = if options.names.is_empty() {
        options.filter.map(str::to_string).into_iter().collect()
    } else {
        selected_names(options)
    };
    args.extend(skip_args(options.skip));

    if let Some(threads) = options.test_threads {
        args.push(format!("--test-threads={threads}"));
    }

    if !args.is_empty() {
        args.insert(0, "--".to_string());
    }

    args
}

fn skip_args(skip: &[String]) -> Vec<String> {
    skip.iter()
        .flat_map(|name| ["--skip".to_string(), name.clone()])
        .collect()
}

pub fn cargo_test(
    root: &Path,
    packages: &[String],
    options: TestOptions<'_>,
) -> Result<CommandOutput> {
    run(root, "cargo", &cargo_test_args(packages, options))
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

/// Whether `cargo nextest` can be invoked in this project.
pub fn nextest_available(root: &Path) -> bool {
    run(
        root,
        "cargo",
        &["nextest".to_string(), "--version".to_string()],
    )
    .map(|output| output.success())
    .unwrap_or(false)
}

/// The nextest argument list, kept separate so it is testable without a
/// nextest installation.
pub fn nextest_args(packages: &[String], options: TestOptions<'_>) -> Vec<String> {
    // A run with no test passes, as PHP Crucible's does; the exit policy
    // decides otherwise (D-033).
    let mut args = vec![
        "nextest".to_string(),
        "run".to_string(),
        "--no-tests".to_string(),
        "pass".to_string(),
        // nextest cancels the tests not yet started after a failure unless
        // told to run them all (D-033).
        if options.stop_on_failure {
            "--fail-fast".to_string()
        } else {
            "--no-fail-fast".to_string()
        },
    ];

    for package in packages {
        args.push("-p".to_string());
        args.push(package.clone());
    }

    args.extend(target_args(options.target));

    if let Some(jobs) = options.jobs {
        args.push("--build-jobs".to_string());
        args.push(jobs.to_string());
    }

    if let Some(threads) = options.test_threads {
        args.push("--test-threads".to_string());
        args.push(threads.to_string());
    }

    if let Some(retries) = options.retries {
        args.push("--retries".to_string());
        args.push(retries.to_string());
    }

    args.extend(nextest_selection(options));
    args
}

/// What selects nextest's tests: the shard, the filter and the exclusions.
fn nextest_selection(options: TestOptions<'_>) -> Vec<String> {
    let mut args = Vec::new();

    if let Some((index, total)) = options.shard {
        args.push("--partition".to_string());
        args.push(format!("hash:{index}/{total}"));
    }

    if options.names.is_empty() {
        args.extend(options.filter.map(str::to_string));
    }

    if !options.names.is_empty() || !options.skip.is_empty() {
        args.push("--".to_string());
        if !options.names.is_empty() {
            args.extend(selected_names(options));
        }
        args.extend(skip_args(options.skip));
    }

    args
}

/// The selected ignored tests, as nextest lists them: the run's packages,
/// shard, filter and exclusions, with `--run-ignored only` (D-033).
pub fn nextest_ignored_args(packages: &[String], options: TestOptions<'_>) -> Vec<String> {
    let mut args: Vec<String> = [
        "nextest",
        "list",
        "--message-format",
        "json",
        "--run-ignored",
        "only",
    ]
    .map(str::to_string)
    .to_vec();

    for package in packages {
        args.push("-p".to_string());
        args.push(package.clone());
    }

    args.extend(nextest_selection(options));
    args
}

pub fn cargo_nextest_ignored(
    root: &Path,
    packages: &[String],
    options: TestOptions<'_>,
) -> Result<CommandOutput> {
    run(root, "cargo", &nextest_ignored_args(packages, options))
}

pub fn cargo_nextest(
    root: &Path,
    packages: &[String],
    options: TestOptions<'_>,
) -> Result<CommandOutput> {
    run(root, "cargo", &nextest_args(packages, options))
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

/// Whether the selected packages have a target Rustdoc can test. A binary-only
/// package has no doctests, and `cargo test --doc` errors instead of skipping.
pub fn has_doctest_target(root: &Path, packages: &[String]) -> bool {
    let Ok(metadata) = cargo_metadata::MetadataCommand::new()
        .current_dir(root.to_path_buf())
        .no_deps()
        .exec()
    else {
        return false;
    };

    metadata.packages.iter().any(|package| {
        (packages.is_empty() || packages.iter().any(|name| name == &package.name))
            && package.targets.iter().any(|target| {
                target.kind.iter().any(|kind| {
                    matches!(
                        kind,
                        cargo_metadata::TargetKind::Lib
                            | cargo_metadata::TargetKind::RLib
                            | cargo_metadata::TargetKind::DyLib
                            | cargo_metadata::TargetKind::ProcMacro
                            | cargo_metadata::TargetKind::CDyLib
                            | cargo_metadata::TargetKind::StaticLib
                    )
                })
            })
    })
}

/// `cargo test --doc` with the run's options, as the tests take them.
pub fn doctest_args(packages: &[String], options: TestOptions<'_>) -> Vec<String> {
    let mut args = cargo_test_args(packages, options);
    if options.target != Some(&crate::catalog::Target::Doc) {
        args.insert(1, "--doc".to_string());
    }
    args
}

pub fn cargo_doctest(
    root: &Path,
    packages: &[String],
    options: TestOptions<'_>,
) -> Result<CommandOutput> {
    run(root, "cargo", &doctest_args(packages, options))
}

pub fn cargo_check(root: &Path, packages: &[String]) -> Result<CommandOutput> {
    let mut args = vec!["check".to_string(), "--all-targets".to_string()];

    for package in packages {
        args.push("-p".to_string());
        args.push(package.clone());
    }

    run(root, "cargo", &args)
}

/// The cargo subcommand a check runs and the command that installs it (D-037).
pub fn check_tool(check: &str) -> Option<(&'static str, &'static str)> {
    match check {
        "coverage" => Some(("llvm-cov", "cargo install cargo-llvm-cov")),
        "mutants" => Some(("mutants", "cargo install cargo-mutants")),
        "cpd" => Some(("cpd", "cargo install cargo-cpd")),
        "fmt" => Some(("fmt", "rustup component add rustfmt")),
        "clippy" => Some(("clippy", "rustup component add clippy")),
        _ => None,
    }
}

/// The step for a tool that is not installed, naming it and its install command.
pub fn missing_tool(subcommand: &str, install: &str) -> String {
    format!("`cargo {subcommand}` is not installed; install it with `{install}`")
}

/// Whether a failed `cargo <subcommand>` failed because the tool is not
/// installed: cargo's or rustup's own words, both measured (D-037).
pub fn tool_missing(output: &CommandOutput, subcommand: &str) -> bool {
    // CI colours both: cargo wraps `error`, rustup wraps `error:` (both measured).
    let stderr = crate::command::without_ansi(&output.stderr);
    let cargo = output.exit_code == Some(101)
        && stderr.contains(&format!("error: no such command: `{subcommand}`"));
    let rustup = stderr.contains(&format!(
        "error: 'cargo-{subcommand}' is not installed for the "
    ));

    cargo || rustup
}

/// How llvm-cov runs: on which toolchain, and whether it instruments branches
/// or conditions (D-036, D-055).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CoverageMode {
    /// `+nightly` when branches or conditions need another toolchain.
    pub toolchain: Option<String>,
    pub branch: bool,
    pub condition: bool,
    /// The directory of the `llvm-cov` and `llvm-profdata` llvm-cov reads the
    /// profiles with, when rustc's own are missing (D-061).
    pub llvm_tools: Option<PathBuf>,
}

/// The toolchain for branch and condition coverage: the default one when it
/// is a nightly, `+nightly` when rustup has one, otherwise the command that
/// installs it.
pub fn branch_toolchain(
    rustc_version: &str,
    nightly_available: bool,
) -> std::result::Result<Option<String>, String> {
    if rustc_version.contains("-nightly") {
        return Ok(None);
    }

    if nightly_available {
        return Ok(Some("+nightly".to_string()));
    }

    Err(
        "the nightly toolchain branch and condition coverage need is not installed; \
         install it with `rustup toolchain install nightly --component llvm-tools-preview`"
            .to_string(),
    )
}

/// Probe the toolchains `branch_toolchain` chooses between.
pub fn coverage_mode(
    root: &Path,
    branch: bool,
    condition: bool,
) -> std::result::Result<CoverageMode, String> {
    if !branch && !condition {
        return Ok(CoverageMode {
            llvm_tools: find_llvm_tools(root),
            ..CoverageMode::default()
        });
    }

    let rustc = stdout(root, "rustc", &["--version"]).unwrap_or_default();
    let nightly = stdout(root, "rustup", &["run", "nightly", "rustc", "--version"]).is_some();
    let toolchain = branch_toolchain(&rustc, nightly)?;

    Ok(CoverageMode {
        // A `+nightly` comes from rustup, whose install command names llvm-tools.
        llvm_tools: toolchain.is_none().then(|| find_llvm_tools(root)).flatten(),
        toolchain,
        branch,
        condition,
    })
}

/// A program's output, when it ran and succeeded.
fn stdout(root: &Path, program: &str, args: &[&str]) -> Option<String> {
    let args = args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>();
    run(root, program, &args)
        .ok()
        .filter(CommandOutput::success)
        .map(|output| output.stdout)
}

/// The major version of the LLVM a `rustc -vV` or an `llvm-cov --version`
/// names: `23` of `LLVM version: 23.1.7` and of `Homebrew LLVM version 23.1.7`.
fn llvm_major(text: &str) -> Option<&str> {
    let (_, rest) = text.split_once("LLVM version")?;
    let major = rest
        .trim_start_matches(':')
        .trim_start()
        .split('.')
        .next()?;
    (!major.is_empty() && major.bytes().all(|byte| byte.is_ascii_digit())).then_some(major)
}

/// Of the directories holding both tools, each with its `llvm-cov --version`,
/// the first whose LLVM major version is the one `rustc -vV` names (D-061).
pub fn matching_llvm_tools(rustc: &str, candidates: &[(PathBuf, String)]) -> Option<PathBuf> {
    let wanted = llvm_major(rustc)?;
    candidates
        .iter()
        .find(|(_, version)| llvm_major(version) == Some(wanted))
        .map(|(dir, _)| dir.clone())
}

/// LLVM tools for llvm-cov when rustc's sysroot has none and neither
/// `LLVM_COV` nor `LLVM_PROFDATA` is set: Homebrew's `rust` ships no
/// llvm-tools, Homebrew's `llvm` has them (D-061). The PATH comes first, then
/// Homebrew's `llvm`, which is not on the PATH.
fn find_llvm_tools(root: &Path) -> Option<PathBuf> {
    if std::env::var_os("LLVM_COV").is_some() || std::env::var_os("LLVM_PROFDATA").is_some() {
        return None;
    }

    let rustc = stdout(root, "rustc", &["-vV"])?;
    let host = rustc.lines().find_map(|line| line.strip_prefix("host: "))?;
    let sysroot = stdout(root, "rustc", &["--print", "sysroot"])?;
    let own = Path::new(sysroot.trim())
        .join("lib/rustlib")
        .join(host.trim())
        .join("bin");
    if own.join("llvm-cov").is_file() {
        return None;
    }

    let path: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect())
        .unwrap_or_default();
    let homebrew = std::env::var_os("HOMEBREW_PREFIX").map(PathBuf::from);

    let candidates: Vec<(PathBuf, String)> = llvm_tool_dirs(path, homebrew, llvm_major(&rustc)?)
        .into_iter()
        .filter(|dir| dir.join("llvm-cov").is_file() && dir.join("llvm-profdata").is_file())
        .filter_map(|dir| {
            let version = stdout(
                root,
                &dir.join("llvm-cov").display().to_string(),
                &["--version"],
            )?;
            Some((dir, version))
        })
        .collect();

    matching_llvm_tools(&rustc, &candidates)
}

/// Where LLVM's tools are, in the order searched, on macOS and Linux: the
/// PATH; Homebrew's `llvm`, which is not on the PATH (`$HOMEBREW_PREFIX`,
/// then Apple silicon's, Intel's and Linux's prefixes); then the versioned
/// directories of Debian and Ubuntu, whose PATH holds `llvm-cov-23` and not
/// `llvm-cov`, and of Fedora's `llvm23` packages (D-061).
fn llvm_tool_dirs(path: Vec<PathBuf>, homebrew: Option<PathBuf>, major: &str) -> Vec<PathBuf> {
    let mut dirs = path;
    dirs.extend(
        homebrew
            .into_iter()
            .chain(["/opt/homebrew", "/usr/local", "/home/linuxbrew/.linuxbrew"].map(PathBuf::from))
            .map(|prefix| prefix.join("opt/llvm/bin")),
    );
    dirs.push(PathBuf::from(format!("/usr/lib/llvm-{major}/bin")));
    dirs.push(PathBuf::from(format!("/usr/lib64/llvm{major}/bin")));
    dirs
}

/// `LLVM_COV` and `LLVM_PROFDATA` naming the tools found, for every llvm-cov call.
fn llvm_tools_env(mode: &CoverageMode) -> Vec<(String, String)> {
    let Some(dir) = &mode.llvm_tools else {
        return Vec::new();
    };

    [("LLVM_COV", "llvm-cov"), ("LLVM_PROFDATA", "llvm-profdata")]
        .into_iter()
        .map(|(name, tool)| (name.to_string(), dir.join(tool).display().to_string()))
        .collect()
}

fn with_toolchain(mode: &CoverageMode, args: &[&str]) -> Vec<String> {
    mode.toolchain
        .iter()
        .map(String::as_str)
        .chain(args.iter().copied())
        .map(str::to_string)
        .collect()
}

/// One instrumented test run; every report reads its profile (D-035).
pub fn llvm_cov_run_args(mode: &CoverageMode) -> Vec<String> {
    let mut args = with_toolchain(mode, &["llvm-cov", "--workspace", "--no-report"]);

    // `--branch` would set `-Z coverage-options=branch` and hide the
    // condition outcomes the run collects (D-055).
    if mode.branch && !mode.condition {
        args.push("--branch".to_string());
    }

    args
}

/// A report from the last instrumented run.
pub fn llvm_cov_report_args(mode: &CoverageMode, report: &[&str]) -> Vec<String> {
    let mut args = with_toolchain(mode, &["llvm-cov", "report"]);

    if mode.branch || mode.condition {
        args.push("--branch".to_string());
    }

    args.extend(report.iter().map(|arg| arg.to_string()));
    args
}

/// The commands of one coverage run, in order; the last one's output is the run's.
/// `--no-report` implies `--no-clean`, so the run first removes the profiles an
/// earlier run left, which the report would otherwise merge (D-035).
pub fn llvm_cov_runs(mode: &CoverageMode) -> Vec<Vec<String>> {
    vec![
        with_toolchain(mode, &["llvm-cov", "clean", "--workspace"]),
        llvm_cov_run_args(mode),
    ]
}

pub fn cargo_llvm_cov(root: &Path, mode: &CoverageMode) -> Result<CommandOutput> {
    let mut env = condition_env(mode);
    env.extend(llvm_tools_env(mode));
    let mut output = None;
    for args in llvm_cov_runs(mode) {
        let step = run_with_env(root, "cargo", &args, &env)?;
        let failed = !step.success();
        output = Some(step);
        if failed {
            break;
        }
    }
    Ok(output.expect("a coverage run has a command"))
}

/// The environment that makes the instrumented run collect condition
/// outcomes; `--branch` on the report renders them (D-055).
fn condition_env(mode: &CoverageMode) -> Vec<(String, String)> {
    if !mode.condition {
        return Vec::new();
    }

    let mut flags = std::env::var("RUSTFLAGS").unwrap_or_default();
    if !flags.is_empty() {
        flags.push(' ');
    }
    flags.push_str("-Z coverage-options=condition");
    vec![("RUSTFLAGS".to_string(), flags)]
}

pub fn cargo_llvm_cov_report(
    root: &Path,
    mode: &CoverageMode,
    report: &[&str],
) -> Result<CommandOutput> {
    run_with_env(
        root,
        "cargo",
        &llvm_cov_report_args(mode, report),
        &llvm_tools_env(mode),
    )
}

/// `cargo mutants --workspace`, narrowed to a diff's lines with `--in-diff` (D-035).
pub fn mutants_args(in_diff: Option<&Path>, iterate: bool) -> Vec<String> {
    let mut args = vec!["mutants".to_string(), "--workspace".to_string()];

    if iterate {
        args.push("--iterate".to_string());
    }

    if let Some(diff) = in_diff {
        args.push("--in-diff".to_string());
        args.push(diff.display().to_string());
    }

    args
}

pub fn cargo_mutants(root: &Path, in_diff: Option<&Path>, iterate: bool) -> Result<CommandOutput> {
    run(root, "cargo", &mutants_args(in_diff, iterate))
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
/// The tests step's failure detail for an executor.
pub fn tests_failure_detail(nextest: bool, output: &CommandOutput) -> String {
    if !nextest {
        return failure_detail(output);
    }

    failure_detail(&CommandOutput {
        exit_code: output.exit_code,
        stdout: output.stdout.clone(),
        stderr: nextest_in_name_order(&output.stderr),
    })
}

/// The test a nextest status line names, `binary test`, when the line is one:
/// `        FAIL [   0.017s] (1/5) repro tests::breaks`.
pub(crate) fn nextest_status_key(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    let (status, rest) = trimmed.split_once(" [")?;
    if status.is_empty()
        || !status
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == ' ')
    {
        return None;
    }
    let (time, rest) = rest.split_once("] ")?;
    if !time.trim().ends_with('s') {
        return None;
    }
    let rest = rest.trim_start();
    let rest = match rest.strip_prefix('(') {
        Some(counter) => counter.split_once(") ")?.1,
        None => rest,
    };
    Some(rest.trim())
}

/// nextest prints each test, with its output, in the order tests finish, so
/// the tail of a failed run ends inside whichever failed last. Each status
/// line and the lines under it are put in test-name order, and so are the
/// summary's status lines, so the detail shows the same test every run.
fn nextest_in_name_order(stderr: &str) -> String {
    let lines = stderr.lines().collect::<Vec<_>>();
    let mut out = Vec::with_capacity(lines.len());
    let mut index = 0;

    while index < lines.len() {
        if nextest_status_key(lines[index]).is_none() {
            out.push(lines[index].to_string());
            index += 1;
            continue;
        }

        // A run of status lines and their output, up to a line that is
        // neither: the separator before the summary, or the summary itself.
        let mut blocks: Vec<(String, Vec<&str>)> = Vec::new();
        while index < lines.len() {
            let line = lines[index];
            if let Some(key) = nextest_status_key(line) {
                blocks.push((key.to_string(), vec![line]));
            } else if line.starts_with(' ') || line.is_empty() {
                blocks.last_mut().expect("a block").1.push(line);
            } else {
                break;
            }
            index += 1;
        }
        blocks.sort_by(|left, right| left.0.cmp(&right.0));
        out.extend(
            blocks
                .into_iter()
                .flat_map(|(_, block)| block.into_iter().map(str::to_string)),
        );
    }

    let mut text = out.join("\n");
    if stderr.ends_with('\n') {
        text.push('\n');
    }
    text
}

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

#[cfg(test)]
mod tests {
    use super::*;

    /// What a run decides on its own: times, `(k/n)` counters, thread ids.
    fn without_run_values(text: &str) -> String {
        text.lines()
            .map(|line| {
                let mut line = line.to_string();
                for (open, close) in [("[", "s]"), ("(", "/5)")] {
                    while let Some(start) = line.find(open) {
                        let Some(end) = line[start..].find(close) else {
                            break;
                        };
                        line.replace_range(start..start + end + close.len(), "");
                    }
                }
                if let Some(start) = line.find("; finished in ") {
                    line.truncate(start);
                }
                if let Some(start) = line.find("' (")
                    && let Some(end) = line[start..].find(") panicked")
                {
                    line.replace_range(start + 1..start + end + 1, "");
                }
                line
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn a_nextest_detail_does_not_depend_on_which_test_failed_last() {
        let detail = |stderr: &str| {
            tests_failure_detail(
                true,
                &CommandOutput {
                    exit_code: Some(100),
                    stdout: String::new(),
                    stderr: stderr.to_string(),
                },
            )
        };
        let a = detail(include_str!("../tests/fixtures/nextest/order-a.stderr"));
        let b = detail(include_str!("../tests/fixtures/nextest/order-b.stderr"));

        assert_eq!(without_run_values(&a), without_run_values(&b));
    }

    #[test]
    fn nextest_args_carry_packages_threads_retries_shard_and_filter() {
        let args = nextest_args(
            &["cart".to_string(), "checkout".to_string()],
            TestOptions {
                filter: Some("adds"),
                retries: Some(2),
                shard: Some((1, 4)),
                test_threads: Some(1),
                jobs: Some(8),
                ..TestOptions::default()
            },
        );

        assert_eq!(
            vec![
                "nextest",
                "run",
                "--no-tests",
                "pass",
                "--no-fail-fast",
                "-p",
                "cart",
                "-p",
                "checkout",
                "--build-jobs",
                "8",
                "--test-threads",
                "1",
                "--retries",
                "2",
                "--partition",
                "hash:1/4",
                "adds",
            ],
            args
        );
    }

    #[test]
    fn nextest_args_omit_unset_options() {
        assert_eq!(
            vec!["nextest", "run", "--no-tests", "pass", "--no-fail-fast"],
            nextest_args(&[], TestOptions::default())
        );
    }

    #[test]
    fn cargo_test_args_give_the_filter_to_libtest_so_doctests_are_selected_too() {
        let args = cargo_test_args(
            &["cart".to_string()],
            TestOptions {
                filter: Some("adds"),
                test_threads: Some(1),
                jobs: Some(4),
                ..TestOptions::default()
            },
        );

        assert_eq!(
            vec![
                "test",
                "--no-fail-fast",
                "--jobs",
                "4",
                "-p",
                "cart",
                "--",
                "adds",
                "--test-threads=1",
            ],
            args
        );
    }

    #[test]
    fn a_selection_by_id_names_its_target_and_its_tests() {
        use crate::catalog::Target;

        let names = ["tests::adds".to_string(), "tests::later".to_string()];
        let target = Target::Test("api".to_string());
        let options = TestOptions {
            filter: Some("ignored"),
            target: Some(&target),
            names: &names,
            ..TestOptions::default()
        };
        assert_eq!(
            [
                "test",
                "--no-fail-fast",
                "-p",
                "app",
                "--test",
                "api",
                "--",
                "--exact",
                "tests::adds",
                "tests::later"
            ]
            .map(str::to_string)
            .to_vec(),
            cargo_test_args(&["app".to_string()], options)
        );
        assert_eq!(
            [
                "--test",
                "api",
                "--",
                "--exact",
                "tests::adds",
                "tests::later"
            ]
            .map(str::to_string)
            .to_vec(),
            nextest_args(&["app".to_string()], options)[7..].to_vec()
        );

        // Rustdoc's names match nothing under --exact; the whole name is a filter.
        let doc = ["src/lib.rs - three (line 12)".to_string()];
        let options = TestOptions {
            target: Some(&Target::Doc),
            names: &doc,
            ..TestOptions::default()
        };
        assert_eq!(
            [
                "test",
                "--no-fail-fast",
                "-p",
                "app",
                "--doc",
                "--",
                "src/lib.rs - three (line 12)"
            ]
            .map(str::to_string)
            .to_vec(),
            cargo_test_args(&["app".to_string()], options)
        );

        for (target, flag) in [
            (Target::Lib, vec!["--lib"]),
            (Target::Bin("serve".to_string()), vec!["--bin", "serve"]),
            (
                Target::Example("demo".to_string()),
                vec!["--example", "demo"],
            ),
            (Target::Bench("speed".to_string()), vec!["--bench", "speed"]),
            (Target::Markdown, vec![]),
        ] {
            assert_eq!(flag, target_args(Some(&target)));
        }
    }

    #[test]
    fn a_selected_doctest_is_asked_for_once() {
        let names = ["src/lib.rs - three (line 12)".to_string()];
        let args = doctest_args(
            &["app".to_string()],
            TestOptions {
                target: Some(&crate::catalog::Target::Doc),
                names: &names,
                ..TestOptions::default()
            },
        );

        assert_eq!(
            1,
            args.iter().filter(|arg| *arg == "--doc").count(),
            "{args:?}"
        );
    }

    #[test]
    fn exclusions_reach_every_runner_as_skip() {
        let skip = ["slow".to_string(), "flaky".to_string()];
        let options = TestOptions {
            filter: Some("tests"),
            skip: &skip,
            test_threads: Some(1),
            ..TestOptions::default()
        };
        let packages = ["nx".to_string()];

        assert_eq!(
            vec![
                "test",
                "--no-fail-fast",
                "-p",
                "nx",
                "--",
                "tests",
                "--skip",
                "slow",
                "--skip",
                "flaky",
                "--test-threads=1",
            ],
            cargo_test_args(&packages, options)
        );
        assert_eq!(
            vec![
                "nextest",
                "run",
                "--no-tests",
                "pass",
                "--no-fail-fast",
                "-p",
                "nx",
                "--test-threads",
                "1",
                "tests",
                "--",
                "--skip",
                "slow",
                "--skip",
                "flaky",
            ],
            nextest_args(&packages, options)
        );
        assert_eq!(
            vec![
                "test",
                "--doc",
                "--no-fail-fast",
                "-p",
                "nx",
                "--",
                "tests",
                "--skip",
                "slow",
                "--skip",
                "flaky",
                "--test-threads=1",
            ],
            doctest_args(&packages, options)
        );
    }

    #[test]
    fn stop_on_failure_uses_each_runners_own_fail_fast() {
        let options = TestOptions {
            stop_on_failure: true,
            ..TestOptions::default()
        };

        assert_eq!(vec!["test"], cargo_test_args(&[], options));
        assert_eq!(
            vec!["nextest", "run", "--no-tests", "pass", "--fail-fast"],
            nextest_args(&[], options)
        );
        assert_eq!(vec!["test", "--doc"], doctest_args(&[], options));
    }

    #[test]
    fn the_ignored_listing_carries_the_runs_selection() {
        let skip = ["slow".to_string()];
        let options = TestOptions {
            filter: Some("alpha"),
            skip: &skip,
            shard: Some((1, 2)),
            test_threads: Some(4),
            retries: Some(2),
            ..TestOptions::default()
        };

        assert_eq!(
            vec![
                "nextest",
                "list",
                "--message-format",
                "json",
                "--run-ignored",
                "only",
                "-p",
                "nx",
                "--partition",
                "hash:1/2",
                "alpha",
                "--",
                "--skip",
                "slow",
            ],
            nextest_ignored_args(&["nx".to_string()], options)
        );
    }

    #[test]
    fn each_coverage_run_starts_from_a_clean_profile() {
        let nightly = CoverageMode {
            toolchain: Some("+nightly".to_string()),
            branch: true,
            condition: false,
            llvm_tools: None,
        };

        assert_eq!(
            vec![
                vec!["+nightly", "llvm-cov", "clean", "--workspace"],
                vec![
                    "+nightly",
                    "llvm-cov",
                    "--workspace",
                    "--no-report",
                    "--branch"
                ],
            ],
            llvm_cov_runs(&nightly)
        );
        assert_eq!(
            vec!["llvm-cov", "clean", "--workspace"],
            llvm_cov_runs(&CoverageMode::default())[0]
        );
    }

    #[test]
    fn coverage_runs_once_and_reports_from_that_run() {
        let stable = CoverageMode::default();
        assert_eq!(
            vec!["llvm-cov", "--workspace", "--no-report"],
            llvm_cov_run_args(&stable)
        );
        assert_eq!(
            vec!["llvm-cov", "report", "--json", "--summary-only"],
            llvm_cov_report_args(&stable, &["--json", "--summary-only"])
        );
    }

    #[test]
    fn branch_coverage_runs_and_reports_on_the_nightly_toolchain() {
        let nightly = CoverageMode {
            toolchain: Some("+nightly".to_string()),
            branch: true,
            condition: false,
            llvm_tools: None,
        };
        assert_eq!(
            vec![
                "+nightly",
                "llvm-cov",
                "--workspace",
                "--no-report",
                "--branch"
            ],
            llvm_cov_run_args(&nightly)
        );
        assert_eq!(
            vec!["+nightly", "llvm-cov", "report", "--branch", "--lcov"],
            llvm_cov_report_args(&nightly, &["--lcov"])
        );
    }

    #[test]
    fn condition_coverage_instruments_conditions_but_reports_branches() {
        let nightly = CoverageMode {
            toolchain: Some("+nightly".to_string()),
            branch: false,
            condition: true,
            llvm_tools: None,
        };

        // No `--branch` on the run, so cargo-llvm-cov cannot replace the
        // condition option; the report still asks for branch rows.
        assert_eq!(
            vec!["+nightly", "llvm-cov", "--workspace", "--no-report"],
            llvm_cov_run_args(&nightly)
        );
        assert_eq!(
            vec!["+nightly", "llvm-cov", "report", "--branch", "--lcov"],
            llvm_cov_report_args(&nightly, &["--lcov"])
        );
        let env = condition_env(&nightly);
        assert_eq!("RUSTFLAGS", env[0].0);
        assert!(
            env[0].1.ends_with("-Z coverage-options=condition"),
            "{env:?}"
        );
    }

    #[test]
    fn llvm_cov_gets_the_llvm_tools_of_rustcs_llvm() {
        // Homebrew's rustc, measured; its sysroot has no llvm-cov.
        let rustc = "rustc 1.100.1 (20ddd0171 2026-11-25) (Homebrew)\n\
                     host: aarch64-apple-darwin\n\
                     LLVM version: 23.1.7\n";
        let older = (
            PathBuf::from("/usr/bin"),
            "Ubuntu LLVM version 22.1.0\n".to_string(),
        );
        let brew = (
            PathBuf::from("/opt/homebrew/opt/llvm/bin"),
            "Homebrew LLVM version 23.1.7\n  Optimized build.\n".to_string(),
        );

        assert_eq!(
            Some(brew.0.clone()),
            matching_llvm_tools(rustc, &[older.clone(), brew.clone()])
        );
        assert_eq!(None, matching_llvm_tools(rustc, &[older]));
        assert_eq!(
            None,
            matching_llvm_tools("rustc 1.100.1\n", std::slice::from_ref(&brew))
        );

        // Each tool is the directory joined with its name, as the platform
        // joins paths: `\` on Windows.
        let tool = |name: &str| brew.0.join(name).display().to_string();
        let expected = vec![
            ("LLVM_COV".to_string(), tool("llvm-cov")),
            ("LLVM_PROFDATA".to_string(), tool("llvm-profdata")),
        ];
        let found = CoverageMode {
            llvm_tools: Some(brew.0.clone()),
            ..CoverageMode::default()
        };
        assert_eq!(expected, llvm_tools_env(&found));
        assert!(llvm_tools_env(&CoverageMode::default()).is_empty());
    }

    #[test]
    fn llvm_tools_are_looked_for_where_macos_and_linux_put_them() {
        let dirs = llvm_tool_dirs(
            vec![PathBuf::from("/usr/bin")],
            Some(PathBuf::from("/opt/brew")),
            "23",
        );
        assert_eq!(
            vec![
                PathBuf::from("/usr/bin"),
                PathBuf::from("/opt/brew/opt/llvm/bin"),
                PathBuf::from("/opt/homebrew/opt/llvm/bin"),
                PathBuf::from("/usr/local/opt/llvm/bin"),
                PathBuf::from("/home/linuxbrew/.linuxbrew/opt/llvm/bin"),
                PathBuf::from("/usr/lib/llvm-23/bin"),
                PathBuf::from("/usr/lib64/llvm23/bin"),
            ],
            dirs
        );
    }

    #[test]
    fn branch_coverage_finds_a_nightly_or_names_the_install() {
        assert_eq!(
            Ok(None),
            branch_toolchain("rustc 1.102.0-nightly (0d885462f 2026-12-07)", false)
        );
        assert_eq!(
            Ok(Some("+nightly".to_string())),
            branch_toolchain("rustc 1.100.1 (20ddd0171 2026-11-25)", true)
        );
        let missing = branch_toolchain("rustc 1.100.1 (20ddd0171 2026-11-25)", false)
            .expect_err("no nightly");
        assert!(
            missing.contains("rustup toolchain install nightly --component llvm-tools-preview"),
            "{missing}"
        );
    }

    #[test]
    fn a_change_narrows_the_mutants_to_its_diff_and_a_resume_iterates() {
        assert_eq!(vec!["mutants", "--workspace"], mutants_args(None, false));
        assert_eq!(
            vec!["mutants", "--workspace", "--iterate"],
            mutants_args(None, true)
        );
        assert_eq!(
            vec![
                "mutants",
                "--workspace",
                "--in-diff",
                "target/crucible/changed.diff"
            ],
            mutants_args(Some(Path::new("target/crucible/changed.diff")), false)
        );
    }

    #[test]
    fn a_missing_tool_is_recognised_from_cargos_and_rustups_words() {
        let missing = |exit_code, stderr: &str| CommandOutput {
            exit_code: Some(exit_code),
            stdout: String::new(),
            stderr: stderr.to_string(),
        };
        let no_such_command = include_str!("../tests/fixtures/missing/no-such-command.stderr");
        let rustup_component = include_str!("../tests/fixtures/missing/rustup-component.stderr");

        assert!(tool_missing(&missing(101, no_such_command), "llvm-cov"));
        // Coloured as CI's cargo and rustup write it: the colour wraps `error`, or `error:`.
        assert!(tool_missing(
            &missing(
                101,
                include_str!("../tests/fixtures/missing/no-such-command-colour.stderr")
            ),
            "llvm-cov"
        ));
        assert!(tool_missing(
            &missing(
                1,
                include_str!("../tests/fixtures/missing/rustup-component-colour.stderr")
            ),
            "fmt"
        ));
        assert!(tool_missing(&missing(1, rustup_component), "fmt"));
        // Another tool's message, or a check that ran and found something, is not missing.
        assert!(!tool_missing(&missing(101, no_such_command), "mutants"));
        assert!(!tool_missing(&missing(1, "Diff in src/lib.rs:1:\n"), "fmt"));
    }
}
