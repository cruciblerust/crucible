//! Markdown documents, configured runners and report-source ingestion.

use super::*;

pub(super) fn markdown_files(root: &Path, packages: &[String]) -> Result<Vec<(PathBuf, PathBuf)>> {
    let mut found = Vec::new();

    for (directory, name) in selection::package_directories(root)? {
        if packages.is_empty() || packages.contains(&name) {
            for file in markdown::files(&directory) {
                found.push((directory.clone(), file));
            }
        }
    }

    Ok(found)
}

/// `rustdoc` arguments for each Markdown test file, after building the
/// libraries they link against as Cargo builds them for tests (D-043); a step
/// that says why when the build or the metadata fails.
pub(super) fn markdown_commands(
    root: &Path,
    packages: &[String],
    files: Vec<(PathBuf, PathBuf)>,
    jobs: Option<u32>,
    options: TestOptions<'_>,
) -> std::result::Result<(Vec<Vec<String>>, String), Step> {
    let mut build = vec![
        "test".to_string(),
        "--no-run".to_string(),
        "--message-format=json-render-diagnostics".to_string(),
    ];
    if let Some(jobs) = jobs {
        build.push("--jobs".to_string());
        build.push(jobs.to_string());
    }
    for package in packages {
        build.push("-p".to_string());
        build.push(package.clone());
    }

    let built = command::run(root, "cargo", &build)
        .map_err(|error| Step::error("markdown", error.to_string(), 0))?;
    if !built.success() {
        let detail = failure_detail(&CommandOutput {
            exit_code: built.exit_code,
            stdout: String::new(),
            stderr: built.stderr,
        });
        return Err(Step::failed("markdown", built.exit_code, detail, 0));
    }

    let metadata = command::run(
        root,
        "cargo",
        &[
            "metadata".to_string(),
            "--format-version".to_string(),
            "1".to_string(),
        ],
    )
    .map_err(|error| Step::error("markdown", error.to_string(), 0))?;
    if !metadata.success() {
        return Err(Step::error("markdown", failure_detail(&metadata), 0));
    }

    let crates = markdown::crates(&metadata.stdout, &built.stdout);
    let canonical = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    // Canonicalize each manifest once, not once per Markdown file.
    let crates_by_directory: std::collections::HashMap<PathBuf, &markdown::Crates> = crates
        .iter()
        .map(|(manifest, crates)| {
            (
                manifest
                    .canonicalize()
                    .unwrap_or_else(|_| manifest.to_path_buf()),
                crates,
            )
        })
        .collect();

    let commands = files
        .into_iter()
        .map(|(directory, file)| {
            let package = crates_by_directory
                .get(&directory)
                .map(|crates| (*crates).clone())
                .unwrap_or_default();
            // Named from the workspace root, so two packages' files never share
            // a name; run in the package's directory, as Cargo runs doctests.
            let relative = file.strip_prefix(&canonical).unwrap_or(&file);
            let run_in = directory.strip_prefix(&canonical).unwrap_or(&directory);
            let run_in = if run_in.as_os_str().is_empty() {
                Path::new(".")
            } else {
                run_in
            };
            markdown::rustdoc_args(relative, run_in, &package, options)
        })
        .collect();

    Ok((commands, metadata.stdout))
}

/// A test a runner lists (D-044), named by its file when the runner names one.
pub(super) struct RunnerListed {
    pub(super) runner: String,
    pub(super) directory: PathBuf,
    pub(super) name: String,
    pub(super) file: Option<String>,
}

impl RunnerListed {
    pub(super) fn label(&self) -> String {
        format!(
            "{} - {}",
            self.file.as_deref().unwrap_or(&self.runner),
            self.name
        )
    }
}

/// What of the Markdown a selection runs (D-045, D-046); `None` is all.
#[derive(Clone, Copy, Default)]
pub(super) struct Markdown<'a> {
    pub(super) documents: Option<&'a [String]>,
    pub(super) runners: Option<&'a [String]>,
}

/// A folder of the run's own for the result files runners write (D-044).
pub(super) fn runner_folder() -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    std::env::temp_dir().join(format!("crucible-runners-{}-{nanos}", std::process::id()))
}

/// The tests each runner with a `list` argv lists (D-044): a stdin runner
/// for each document holding its blocks, a report source once.
pub(super) fn list_runners(
    root: &Path,
    metadata: &str,
    files: &[(PathBuf, PathBuf)],
    config: &Config,
) -> Result<Vec<RunnerListed>> {
    let metadata = config.overlay_metadata(metadata)?;
    let metadata = metadata.as_str();
    let canonical = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let folder = runner_folder();
    let mut names = Vec::new();

    let outcome = (|| -> Result<()> {
        std::fs::create_dir_all(&folder)?;
        let list = |runner: &runners::Runner,
                    directory: &Path,
                    input: Option<&str>|
         -> Result<Vec<(String, Option<String>)>> {
            let results = folder.join(format!("{}.list", runner.name));
            let listing = runners::Runner {
                argv: runner.list.clone(),
                ..runner.clone()
            };
            let (_, text) = invoke(&listing, directory, input, &results, TestOptions::default())?;
            runners::listed(&text)
        };

        let configured = runners::Configured::new(metadata)?;
        for (directory, file) in files {
            let markdown = std::fs::read_to_string(file)?;
            let document = file.strip_prefix(&canonical).unwrap_or(file);
            for runner in configured.for_package(directory)? {
                if !runner.stdin || runner.list.is_empty() {
                    continue;
                }
                if let Some(code) = runners::compile(&markdown, &runner.name) {
                    for (name, _) in list(&runner, directory, Some(&code))? {
                        names.push(RunnerListed {
                            runner: runner.name.clone(),
                            directory: directory.clone(),
                            name,
                            file: Some(catalog::relative(&canonical, document)),
                        });
                    }
                }
            }
        }

        let directories = selection::package_directories(root)?
            .into_iter()
            .map(|(directory, _)| directory)
            .collect::<Vec<_>>();
        for (directory, runner) in configured.report_sources(&canonical, &directories)? {
            if !runner.list.is_empty() {
                for (name, file) in list(&runner, &directory, None)? {
                    names.push(RunnerListed {
                        runner: runner.name.clone(),
                        directory: directory.clone(),
                        name,
                        file: file.map(|file| catalog::relative(&canonical, Path::new(&file))),
                    });
                }
            }
        }
        Ok(())
    })();

    let _ = std::fs::remove_dir_all(&folder);
    outcome.map(|()| names)
}

/// Run `runner` in `directory`, `input` piped in when given, and its result's
/// text: the file `{results}` names when its argv holds it, else its stdout.
pub(super) fn invoke(
    runner: &runners::Runner,
    directory: &Path,
    input: Option<&str>,
    results: &Path,
    options: TestOptions<'_>,
) -> Result<(CommandOutput, String)> {
    let args = runners::command(runner, results, options);
    let output = match input {
        Some(input) => command::run_with_input(directory, &args[0], &args[1..], input)?,
        None => command::run(directory, &args[0], &args[1..])?,
    };
    let text = if runner.argv.iter().any(|arg| arg.contains("{results}")) {
        std::fs::read_to_string(results).unwrap_or_default()
    } else {
        output.stdout.clone()
    };
    Ok((output, text))
}

/// How a runner's tests are named (D-044).
#[derive(Clone, Copy)]
pub(super) enum Label<'a> {
    /// By the `.crucible.md` document whose blocks were piped in.
    Document(&'a Path),
    /// By the file the runner names for each test, from the workspace root.
    Source(&'a Path),
}

impl Label<'_> {
    fn test(self, runner: &runners::Runner, test: &runners::TestResult) -> String {
        match self {
            Label::Document(document) => runners::test_id(document, test),
            Label::Source(root) => runners::report_id(root, &runner.name, test),
        }
    }

    fn heading(self, runner: &runners::Runner) -> String {
        match self {
            Label::Document(document) => format!("{} ({})", document.display(), runner.name),
            Label::Source(_) => runner.name.clone(),
        }
    }
}

/// What runners report, folded into a step (D-044).
#[derive(Default)]
pub(super) struct RunnerTotals {
    ran: usize,
    skipped: usize,
    failures: Vec<String>,
    exit_code: Option<i32>,
}

/// Run one runner, `input` piped in when it takes standard input, and fold
/// its result into `totals`, each test named after `label`.
#[allow(clippy::too_many_arguments)]
pub(super) fn fold_runner(
    runner: &runners::Runner,
    directory: &Path,
    input: Option<&str>,
    label: Label<'_>,
    folder: &Path,
    options: TestOptions<'_>,
    progress: &Progress,
    totals: &mut RunnerTotals,
) -> Result<()> {
    std::fs::create_dir_all(folder)?;
    let results = folder.join(format!("{}.results", runner.name));
    let _ = std::fs::remove_file(&results);
    let (output, text) = invoke(runner, directory, input, &results, options)?;

    let tests = match runners::read(runner.format, &text, runner.source.as_deref()) {
        Ok(tests) => tests,
        Err(error) => {
            totals.exit_code = output.exit_code.filter(|code| *code != 0).or(Some(1));
            totals.failures.push(format!(
                "---- {} ----\n{error}\n{}",
                label.heading(runner),
                failure_detail(&output)
            ));
            return Ok(());
        }
    };

    if runners::unexplained_failure(output.success(), &tests) {
        // Standard output is the result document; the reason is on stderr.
        let reason = if text == output.stdout {
            CommandOutput {
                exit_code: output.exit_code,
                stdout: String::new(),
                stderr: output.stderr.clone(),
            }
        } else {
            output.clone()
        };
        totals.exit_code = output.exit_code.or(Some(1));
        totals.failures.push(format!(
            "---- {} ----\nthe runner exited {} reporting {} test(s) and no failure\n{}",
            label.heading(runner),
            output
                .exit_code
                .map_or_else(|| "by a signal".to_string(), |code| code.to_string()),
            tests.len(),
            failure_detail(&reason)
        ));
    }

    for test in tests {
        let id = label.test(runner, &test);
        let outcome = match test.outcome {
            runners::TestOutcome::Passed => Outcome::Passed,
            runners::TestOutcome::Failed => Outcome::Failed,
            runners::TestOutcome::Skipped => Outcome::Skipped,
        };
        match outcome {
            Outcome::Skipped => totals.skipped += 1,
            _ => totals.ran += 1,
        }
        if outcome == Outcome::Failed {
            totals.exit_code = output.exit_code.filter(|code| *code != 0).or(Some(1));
            totals
                .failures
                .push(format!("---- {id} ----\n{}", test.output));
        }
        progress.send(Event::TestFinished { name: id, outcome });
    }

    Ok(())
}

/// Each document's blocks of a tag whose runner reads standard input, piped
/// to it (D-044).
pub(super) fn run_runners(
    root: &Path,
    metadata: &str,
    files: &[(PathBuf, PathBuf)],
    options: TestOptions<'_>,
    progress: &Progress,
    only: Option<&[String]>,
    config: &Config,
) -> Result<RunnerTotals> {
    let metadata = config.overlay_metadata(metadata)?;
    let metadata = metadata.as_str();
    let mut totals = RunnerTotals::default();
    let canonical = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let folder = runner_folder();

    let outcome = (|| -> Result<()> {
        let configured = runners::Configured::new(metadata)?;
        for (directory, file) in files {
            let runners = configured.for_package(directory)?;
            let markdown = std::fs::read_to_string(file)?;
            let document = file.strip_prefix(&canonical).unwrap_or(file);

            for runner in runners
                .iter()
                .filter(|runner| runner.stdin)
                .filter(|runner| only.is_none_or(|only| only.contains(&runner.name)))
            {
                if let Some(code) = runners::compile(&markdown, &runner.name) {
                    fold_runner(
                        runner,
                        directory,
                        Some(&code),
                        Label::Document(document),
                        &folder,
                        options,
                        progress,
                        &mut totals,
                    )?;
                }
            }
        }
        Ok(())
    })();

    let _ = std::fs::remove_dir_all(&folder);
    outcome.map(|()| totals)
}

/// A step for each report source of the selected packages and the workspace:
/// the tool's own tests, run as it defines them, its report read (D-044).
#[allow(clippy::too_many_arguments)]
pub(super) fn run_report_sources(
    cli: &Cli,
    root: &Path,
    config: &Config,
    report: &mut Report,
    progress: &Progress,
    options: TestOptions<'_>,
    tests_failed: bool,
    only: Option<&[String]>,
) -> (Option<usize>, Option<usize>) {
    if only.is_some_and(<[String]>::is_empty) {
        return (Some(0), Some(0));
    }
    let options = TestOptions {
        target: None,
        names: &[],
        ..options
    };
    let metadata = match command::run(
        root,
        "cargo",
        &[
            "metadata".to_string(),
            "--format-version".to_string(),
            "1".to_string(),
        ],
    ) {
        Ok(output) if output.success() => output.stdout,
        _ => return (Some(0), Some(0)),
    };
    let canonical = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let directories = selection::package_directories(root)
        .unwrap_or_default()
        .into_iter()
        .filter(|(_, name)| report.packages.is_empty() || report.packages.contains(name))
        .map(|(directory, _)| directory)
        .collect::<Vec<_>>();
    let metadata = match config.overlay_metadata(&metadata) {
        Ok(metadata) => metadata,
        Err(error) => {
            record(
                report,
                progress,
                Step::error("runners", error.to_string(), 0),
            );
            return (None, None);
        }
    };
    let sources = match runners::report_sources(&metadata, &canonical, &directories) {
        Ok(sources) => sources
            .into_iter()
            .filter(|(_, runner)| only.is_none_or(|only| only.contains(&runner.name)))
            .collect::<Vec<_>>(),
        Err(error) => {
            record(
                report,
                progress,
                Step::error("runners", error.to_string(), 0),
            );
            return (None, None);
        }
    };

    let mut ran = Some(0);
    let mut skipped = Some(0);
    for (directory, runner) in sources {
        if !runs_doctests(
            cli.stop_on_failure,
            tests_failed
                || report
                    .steps
                    .iter()
                    .any(|step| step.outcome == Outcome::Failed),
        ) {
            record(
                report,
                progress,
                Step::skipped(
                    runner.name.clone(),
                    "the run stopped at the first failure",
                    0,
                ),
            );
            continue;
        }
        let folder = runner_folder();
        let started = Instant::now();
        let mut totals = RunnerTotals::default();
        let outcome = fold_runner(
            &runner,
            &directory,
            None,
            Label::Source(&canonical),
            &folder,
            options,
            progress,
            &mut totals,
        );
        let _ = std::fs::remove_dir_all(&folder);
        let elapsed = started.elapsed().as_millis();

        let step = match outcome {
            Err(error) => {
                ran = None;
                skipped = None;
                Step::error(runner.name.clone(), error.to_string(), elapsed)
            }
            Ok(()) if totals.failures.is_empty() => {
                Step::passed(runner.name.clone(), Some(0), elapsed)
            }
            Ok(()) => Step::failed(
                runner.name.clone(),
                totals.exit_code,
                totals.failures.join("\n"),
                elapsed,
            ),
        };
        ran = ran.map(|count| count + totals.ran);
        skipped = skipped.map(|count| count + totals.skipped);
        record(report, progress, step);
    }

    (ran, skipped)
}

/// What `cargo cpd` reads under `root`, relative to it: the `.rs` files and
/// manifests git does not ignore, and the `.crucible.md` files beside them.
pub(super) fn cpd_sources(root: &Path) -> Vec<String> {
    let wanted = |path: &str| {
        let read = path.ends_with(".rs")
            || path.ends_with(markdown::SUFFIX)
            || path == "Cargo.toml"
            || path.ends_with("/Cargo.toml");
        read && !path
            .split('/')
            .any(|part| part == "target" || part == "node_modules" || part.starts_with('.'))
    };
    let args = [
        "ls-files",
        "--cached",
        "--others",
        "--exclude-standard",
        "-z",
    ]
    .map(str::to_string);

    match command::run(root, "git", &args) {
        Ok(output) if output.success() => {
            let mut files = output
                .stdout
                .split('\0')
                .filter(|path| !path.is_empty() && wanted(path) && root.join(path).is_file())
                .map(str::to_string)
                .collect::<Vec<_>>();
            files.sort();
            files.dedup();
            files
        }
        // Not a repository: every file, as cpd walks one.
        _ => {
            let mut files = Vec::new();
            let mut directories = vec![PathBuf::new()];
            while let Some(directory) = directories.pop() {
                let Ok(entries) = std::fs::read_dir(root.join(&directory)) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let relative = directory.join(entry.file_name());
                    let name = relative.to_string_lossy().replace('\\', "/");
                    if entry.path().is_dir() {
                        let part = entry.file_name().to_string_lossy().to_string();
                        if part != "target" && part != "node_modules" && !part.starts_with('.') {
                            directories.push(relative);
                        }
                    } else if wanted(&name) {
                        files.push(name);
                    }
                }
            }
            files.sort();
            files
        }
    }
}

/// The clones that touch a `.crucible.md` (D-043). The sources and each
/// Markdown file compiled to Rust, every line on its Markdown line, go to a
/// folder of this run's own, which `cargo cpd` scans; a clone in a compiled
/// file is named by its `.md`. The project's own scan keeps its orphans and
/// its other clones, so this one leaves both out.
pub(super) fn cpd_markdown(root: &Path, changed: Option<&str>) -> Result<Vec<String>> {
    let sources = cpd_sources(root);
    if !sources.iter().any(|path| path.ends_with(markdown::SUFFIX)) {
        return Ok(Vec::new());
    }

    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let folder = std::env::temp_dir().join(format!("crucible-cpd-{}-{nanos}", std::process::id()));

    let scanned = (|| -> Result<CommandOutput> {
        for path in &sources {
            let (target, text) = if path.ends_with(markdown::SUFFIX) {
                (
                    folder.join(format!("{path}.rs")),
                    markdown::compile(&std::fs::read_to_string(root.join(path))?),
                )
            } else {
                (folder.join(path), std::fs::read_to_string(root.join(path))?)
            };
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(target, text)?;
        }

        command::run(
            root,
            "cargo",
            &[
                "cpd".to_string(),
                "--format".to_string(),
                "json".to_string(),
                "--no-orphans".to_string(),
                folder.display().to_string(),
            ],
        )
    })();
    let _ = std::fs::remove_dir_all(&folder);
    let scanned = scanned?;

    if !matches!(scanned.exit_code, Some(0 | 1)) {
        anyhow::bail!("{}", failure_detail(&scanned));
    }

    let changed = match changed {
        Some(reference) => Some(selection::changed_files_since(root, reference)?),
        None => None,
    };

    Ok(markdown::markdown_clones(
        &scanned.stdout,
        changed.as_deref(),
    ))
}

/// The `markdown` step: each `.crucible.md` run by `rustdoc --test` with the
/// crates Cargo gives its package's doctests (D-043). No step when there is no
/// such file; the counts feed the exit policy, as the doctests' do.
#[allow(clippy::too_many_arguments)]
pub(super) fn run_markdown(
    cli: &Cli,
    root: &Path,
    config: &Config,
    report: &mut Report,
    progress: &Progress,
    options: TestOptions<'_>,
    tests_failed: bool,
    selected: Markdown<'_>,
) -> (Option<usize>, Option<usize>) {
    let started = Instant::now();
    let elapsed = || started.elapsed().as_millis();
    let canonical = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());

    // A selection runs rustdoc on the documents its tests are in (D-045) and
    // the runners it names (D-046), each on every document.
    let rustdoc_runs = |file: &PathBuf| {
        selected
            .documents
            .is_none_or(|documents| documents.contains(&catalog::relative(&canonical, file)))
    };
    let files = match markdown_files(root, &report.packages) {
        Ok(files) if files.is_empty() => return (Some(0), Some(0)),
        Ok(files)
            if !files.iter().any(|(_, file)| rustdoc_runs(file))
                && selected.runners.is_some_and(<[String]>::is_empty) =>
        {
            return (Some(0), Some(0));
        }
        Ok(files) => files,
        Err(error) => {
            record(
                report,
                progress,
                Step::error("markdown", error.to_string(), 0),
            );
            return (None, None);
        }
    };

    if !runs_doctests(cli.stop_on_failure, tests_failed) {
        record(
            report,
            progress,
            Step::skipped("markdown", "the run stopped at the first failure", 0),
        );
        return (Some(0), Some(0));
    }

    let documents = files
        .iter()
        .filter(|(_, file)| rustdoc_runs(file))
        .cloned()
        .collect::<Vec<_>>();
    let (commands, metadata) =
        match markdown_commands(root, &report.packages, documents, cli.jobs, options) {
            Ok(planned) => planned,
            Err(mut step) => {
                step.duration_ms = elapsed();
                record(report, progress, step);
                return (None, None);
            }
        };
    let rustdoc = std::env::var("RUSTDOC").unwrap_or_else(|_| "rustdoc".to_string());

    let mut ran = Some(0);
    let mut ignored = Some(0);
    let mut failures = Vec::new();
    let mut exit_code = Some(0);
    let mut anything_ran = !commands.is_empty();

    for args in commands {
        let output = run_streaming(root, &rustdoc, &args, &[], |stream, line| {
            if stream == Stream::Stdout
                && let Some(event) = cargo_event(line)
            {
                progress.send(event);
            }
        });

        match output {
            Ok(output) => {
                ran = ran.zip(libtest_ran(&output.stdout)).map(|(a, b)| a + b);
                ignored = ignored
                    .zip(libtest_ignored(&output.stdout))
                    .map(|(a, b)| a + b);
                if !output.success() {
                    exit_code = output.exit_code;
                    failures.push(failure_detail(&output));
                    if cli.stop_on_failure {
                        break;
                    }
                }
            }
            Err(error) => {
                record(
                    report,
                    progress,
                    Step::error("markdown", error.to_string(), elapsed()),
                );
                return (None, None);
            }
        }
    }

    // The blocks in other languages, through the runner each tag names (D-044);
    // a runner's tests are selected by suite (D-046), not by id.
    if !(cli.stop_on_failure && !failures.is_empty()) {
        let options = TestOptions {
            target: None,
            names: &[],
            ..options
        };
        match run_runners(
            root,
            &metadata,
            &files,
            options,
            progress,
            selected.runners,
            config,
        ) {
            Ok(totals) => {
                anything_ran |= totals.ran + totals.skipped > 0 || !totals.failures.is_empty();
                ran = ran.map(|count| count + totals.ran);
                ignored = ignored.map(|count| count + totals.skipped);
                if !totals.failures.is_empty() {
                    exit_code = totals.exit_code;
                    failures.extend(totals.failures);
                }
            }
            Err(error) => {
                record(
                    report,
                    progress,
                    Step::error("markdown", error.to_string(), elapsed()),
                );
                return (None, None);
            }
        }
    }

    // A selection records the step only when something in it ran (D-046).
    if selected.documents.is_some() && !anything_ran {
        return (ran, ignored);
    }

    let step = if failures.is_empty() {
        Step::passed("markdown", Some(0), elapsed())
    } else {
        Step::failed("markdown", exit_code, failures.join("\n"), elapsed())
    };
    record(report, progress, step);

    (ran, ignored)
}
