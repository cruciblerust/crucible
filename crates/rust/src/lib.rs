mod catalog;
mod checks;
mod clover;
mod command;
mod completion;
mod config;
mod coverage;
mod coverage_xml;
mod cpd;
mod doctor;
mod events;
#[cfg(test)]
mod fixtures;
mod framework;
mod init;
mod laravel;
mod markdown;
mod mutants;
mod order;
mod ordered;
mod paths;
mod plugins;
mod progress;
mod readers;
mod report;
mod reproducible;
mod runner;
mod runners;
mod selection;
mod state;
mod tui;
mod watch;

use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use clap::{CommandFactory, Parser, ValueEnum};

use checks::{CheckFormat, load_with as load_checks_with, summarize_crucible_json};
use command::{CommandOutput, Stream, run_streaming, run_with_env_timeout};
use config::Config;
use cpd::summarize as cpd_summary;
use doctor::diagnose;
use events::{EventLog, Rendering};
use laravel::{analyze_with as analyze_laravel, is_laravel_app};
use progress::{Event, NextestStream, Phase, Progress, SharedLog, cargo_event};
use report::{Finding, Format, Outcome, Render, Report, Step};
use runner::{
    CoverageMode, TestOptions, cargo_check, cargo_clippy, cargo_cpd, cargo_doctest, cargo_fmt,
    cargo_llvm_cov, cargo_llvm_cov_report, cargo_mutants, cargo_nextest, cargo_nextest_ignored,
    cargo_test, cargo_test_args, cargo_test_list, coverage_mode, failure_detail,
    has_doctest_target, nextest_args, nextest_available, tests_failure_detail,
};
use runner::{check_tool, missing_tool, tool_missing};
use selection::{changed_files_since, packages_for};
use state::{clear_last_failed, last_failed_packages, record_last_failed};
use tui::Capabilities;
use watch::snapshot;

#[derive(Debug, Clone, Parser)]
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

    /// Live progress view: auto, plain, console, map, console-fullscreen,
    /// map-fullscreen, or a progress-view plugin's name (D-050).
    #[arg(long, value_name = "VIEW", default_value = "auto", value_parser = parse_view)]
    view: ViewArg,

    /// Feed the live event stream to a subscriber plugin; repeatable (D-050).
    #[arg(long = "subscriber", value_name = "NAME", conflicts_with_all = EVENT_LOG_CONFLICTS)]
    subscribers: Vec<String>,

    /// Test executor. auto uses nextest when it is installed.
    #[arg(long, value_enum, default_value_t = ExecutorChoice::Auto)]
    executor: ExecutorChoice,

    /// Check the toolchain and project instead of running tests.
    #[arg(
        long,
        conflicts_with_all = [
            "checks",
            "changed",
            "related",
            "last_failed",
            "list",
            "retries",
            "shard",
            "filter",
            "watch"
        ]
    )]
    doctor: bool,

    /// Re-run when source files change. Ctrl-C stops it.
    #[arg(long, conflicts_with_all = ["list", "doctor"])]
    watch: bool,

    /// Run checks without running tests; needs --check or a configured check.
    #[arg(
        long,
        conflicts_with_all = ["doctor", "list", "retries", "shard", "filter", "executor"]
    )]
    no_tests: bool,

    /// Write an extra report to a file, as FORMAT=PATH; repeatable.
    #[arg(
        long = "report",
        value_name = "FORMAT=PATH",
        value_parser = parse_report_target,
        conflicts_with = "list"
    )]
    reports: Vec<ReportTarget>,

    /// Write the live event stream as NDJSON to FILE (D-034).
    #[arg(long, value_name = "FILE", conflicts_with_all = EVENT_LOG_CONFLICTS)]
    log_events_json: Option<PathBuf>,

    /// Write the live event stream as `seq event` lines to FILE.
    #[arg(long, value_name = "FILE", conflicts_with_all = EVENT_LOG_CONFLICTS)]
    log_events_text: Option<PathBuf>,

    /// Write the live event stream as `seq event key=value` lines to FILE.
    #[arg(long, value_name = "FILE", conflicts_with_all = EVENT_LOG_CONFLICTS)]
    log_events_verbose: Option<PathBuf>,

    /// Write a starter crucible.toml into the project root (D-053).
    #[arg(long, exclusive = true)]
    init: bool,

    /// Read configuration from FILE instead of crucible.toml.
    #[arg(long, value_name = "FILE", conflicts_with = "no_config")]
    config: Option<PathBuf>,

    /// Ignore crucible.toml, tests/crucible.toml and Cargo metadata configuration.
    #[arg(long, conflicts_with = "config")]
    no_config: bool,

    /// Print the manual; the same as `cargo crucible manual` (D-053).
    #[arg(long, exclusive = true)]
    manual: bool,

    /// Replace the progress output with TeamCity service messages (D-049).
    #[arg(long, conflicts_with_all = ["testdox", "watch", "list", "doctor"])]
    teamcity: bool,

    /// Replace the progress output with the testdox documentation (D-049).
    #[arg(long, conflicts_with_all = ["watch", "list", "doctor"])]
    testdox: bool,

    /// Write the testdox documentation as text to FILE.
    #[arg(long, value_name = "FILE", conflicts_with_all = EVENT_LOG_CONFLICTS)]
    testdox_text: Option<PathBuf>,

    /// Write the testdox documentation as an HTML page to FILE.
    #[arg(long, value_name = "FILE", conflicts_with_all = EVENT_LOG_CONFLICTS)]
    testdox_html: Option<PathBuf>,

    /// Write the testdox tally alone to FILE.
    #[arg(long, value_name = "FILE", conflicts_with_all = EVENT_LOG_CONFLICTS)]
    testdox_summary: Option<PathBuf>,

    /// Write an Open Test Reporting event log to FILE.
    #[arg(long, value_name = "FILE", conflicts_with_all = EVENT_LOG_CONFLICTS)]
    log_otr: Option<PathBuf>,

    /// Print the tab-completion script for a shell and exit.
    #[arg(long, value_enum, value_name = "SHELL")]
    completion: Option<completion::Shell>,

    /// Leave out what the run's timing decides in what is written for machines, and stamp
    /// times with SOURCE_DATE_EPOCH (the epoch when unset), so two runs write the same bytes.
    #[arg(long)]
    reproducible: bool,

    /// Fail the coverage step below this line coverage, judged as printed
    /// (two places); asks for the coverage check (D-035).
    #[arg(long, value_name = "PERCENT", value_parser = parse_percent)]
    min: Option<f64>,

    /// Also collect branch coverage, on a nightly toolchain; runs the coverage check (D-036).
    #[arg(long)]
    coverage_branch: bool,

    /// Also collect condition coverage, on a nightly toolchain; runs the coverage check (D-055).
    #[arg(long)]
    coverage_condition: bool,

    /// Also collect path coverage, from an instrumented copy of the workspace;
    /// runs the coverage check (D-060).
    #[arg(long)]
    path_coverage: bool,

    /// Write llvm-cov's Cobertura XML to FILE; runs the coverage check.
    #[arg(long, value_name = "FILE")]
    coverage_cobertura: Option<PathBuf>,

    /// Write llvm-cov's HTML report into DIR; runs the coverage check.
    #[arg(long, value_name = "DIR")]
    coverage_html: Option<PathBuf>,

    /// Write llvm-cov's text report to FILE; runs the coverage check.
    #[arg(long, value_name = "FILE")]
    coverage_text: Option<PathBuf>,

    /// Write llvm-cov's LCOV to FILE; runs the coverage check.
    #[arg(long, value_name = "FILE")]
    coverage_lcov: Option<PathBuf>,

    /// Write a Clover XML report to FILE; runs the coverage check (D-039).
    #[arg(long, value_name = "FILE")]
    coverage_clover: Option<PathBuf>,

    /// Write an OpenClover XML report to FILE; runs the coverage check (D-039).
    #[arg(long, value_name = "FILE")]
    coverage_openclover: Option<PathBuf>,

    /// Write a Crap4J XML report to FILE; runs the coverage check (D-040).
    #[arg(long, value_name = "FILE")]
    coverage_crap4j: Option<PathBuf>,

    /// Write PHPUnit's coverage XML into DIR; runs the coverage check (D-051).
    #[arg(long, value_name = "DIR")]
    coverage_xml: Option<PathBuf>,

    /// Retry failing tests N times; needs cargo nextest.
    #[arg(long, value_name = "N", conflicts_with = "list")]
    retries: Option<u32>,

    /// Run the Mth of N hash-stable shards; needs cargo nextest.
    #[arg(long, value_name = "M/N", value_parser = parse_shard, conflicts_with = "list")]
    shard: Option<(u32, u32)>,

    /// Number of test threads; passed to cargo or nextest.
    #[arg(
        long,
        value_name = "N",
        value_parser = parse_positive,
        conflicts_with_all = ["list", "doctor", "no_tests"]
    )]
    test_threads: Option<u32>,

    /// Stop at the first failure: nextest cancels the tests not yet started,
    /// cargo finishes the failing test binary and skips the rest.
    #[arg(long, conflicts_with_all = ["list", "doctor", "no_tests"])]
    stop_on_failure: bool,

    /// Turn on every fail-on option.
    #[arg(long, conflicts_with_all = ["list", "doctor", "no_tests"])]
    fail_on_all_issues: bool,

    /// Fail the run when a test passed only on retry; needs cargo nextest's retries.
    #[arg(long, conflicts_with_all = ["list", "doctor", "no_tests"])]
    fail_on_flaky: bool,

    /// Fail the run when it ran no test; the default (D-057).
    #[arg(long, conflicts_with_all = ["list", "doctor", "no_tests", "no_fail_on_empty_test_suite"])]
    fail_on_empty_test_suite: bool,

    /// Pass a run that ran no test (D-057).
    #[arg(
        long,
        visible_alias = "do-not-fail-on-empty-test-suite",
        conflicts_with_all = ["list", "doctor", "no_tests"]
    )]
    no_fail_on_empty_test_suite: bool,

    /// Fail the run when a selected test is ignored (D-033).
    #[arg(long, conflicts_with_all = ["list", "doctor", "no_tests"])]
    fail_on_skipped: bool,

    /// Leave out tests whose name contains NAME; repeatable. Passed as `--skip`.
    #[arg(
        long,
        value_name = "NAME",
        conflicts_with_all = ["list", "doctor", "no_tests"]
    )]
    exclude_filter: Vec<String>,

    /// Number of build jobs; passed to cargo or nextest.
    #[arg(
        long,
        value_name = "N",
        value_parser = parse_positive,
        conflicts_with_all = ["list", "doctor", "no_tests"]
    )]
    jobs: Option<u32>,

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

    /// Run checks after the tests; repeat or comma-separate.
    /// Supported: cpd, fmt, clippy, coverage, mutants, typecheck, laravel.
    #[arg(long = "check", value_delimiter = ',')]
    checks: Vec<String>,

    /// List tests instead of running them.
    #[arg(long)]
    list: bool,

    /// Run the tests in this order, each alone, through Crucible's executor (D-047).
    #[arg(long, value_enum, value_name = "ORDER", default_value_t = order::OrderBy::Default)]
    order_by: order::OrderBy,

    /// List the slowest tests, each with its share of the tests' time (D-048).
    #[arg(long, conflicts_with_all = ["list", "doctor", "no_tests"])]
    profile: bool,

    /// The seed for --order-by random, so an order can be replayed.
    #[arg(long, value_name = "N")]
    random_order_seed: Option<u64>,

    /// Run every selected test N times, pass or fail, through Crucible's executor.
    #[arg(long, value_name = "N", value_parser = parse_positive)]
    repeat: Option<u32>,

    /// Run only these suites: lib, bin:<n>, test:<n>, example:<n>, bench:<n>, doc, md,
    /// or a runner's name; comma-separate (D-046).
    #[arg(long, value_name = "SUITE", value_delimiter = ',')]
    testsuite: Vec<String>,

    /// Never run these suites; exclusion wins over --testsuite.
    #[arg(long, value_name = "SUITE", value_delimiter = ',')]
    exclude_testsuite: Vec<String>,

    /// Run only tests marked with one of these groups.
    #[arg(long, value_name = "GROUP", value_delimiter = ',')]
    group: Vec<String>,

    /// Never run tests marked with one of these groups; exclusion wins.
    #[arg(long, value_name = "GROUP", value_delimiter = ',')]
    exclude_group: Vec<String>,

    /// Run the test with this id, as --list-tests-json gives it; repeatable.
    #[arg(long, value_name = "ID")]
    run_test_id: Vec<String>,

    /// Run the ids listed in FILE, one per line, `#` starting a comment.
    #[arg(long, value_name = "FILE")]
    test_id_filter_file: Option<PathBuf>,

    /// Run the tests declared in the files listed in FILE, one per line.
    #[arg(long, value_name = "FILE")]
    test_files_file: Option<PathBuf>,

    /// List the test suites.
    #[arg(long, conflicts_with_all = ["list", "doctor", "watch", "no_tests"])]
    list_suites: bool,

    /// List the groups the tests are marked with.
    #[arg(long, conflicts_with_all = ["list", "doctor", "watch", "no_tests"])]
    list_groups: bool,

    /// List the todo tests: the open work.
    #[arg(long, conflicts_with_all = ["list", "doctor", "watch", "no_tests"])]
    todos: bool,

    /// Narrow --todos to one assignee.
    #[arg(long, value_name = "NAME", requires = "todos")]
    assignee: Option<String>,

    /// Narrow --todos to one issue.
    #[arg(long, value_name = "ID", requires = "todos")]
    issue: Option<String>,

    /// List the tests as one JSON document, each with its id, file, name and line (D-045).
    #[arg(long, conflicts_with_all = ["list", "doctor", "watch", "no_tests"])]
    list_tests_json: bool,

    /// List the Laravel rules and what each reports.
    #[arg(long, conflicts_with_all = RULE_MODE_CONFLICTS, conflicts_with = "explain")]
    rules: bool,

    /// Explain one Laravel rule.
    #[arg(long, value_name = "RULE", conflicts_with_all = RULE_MODE_CONFLICTS)]
    explain: Option<String>,

    /// A test-name filter, passed to cargo test.
    #[arg(value_name = "FILTER")]
    filter: Option<String>,
}

/// The event stream describes one test run (D-034).
const EVENT_LOG_CONFLICTS: [&str; 5] = ["list", "doctor", "watch", "rules", "explain"];

/// `--rules` and `--explain` read no project and run nothing (D-031).
const RULE_MODE_CONFLICTS: [&str; 23] = [
    "doctor",
    "watch",
    "no_tests",
    "reports",
    "retries",
    "shard",
    "test_threads",
    "exclude_filter",
    "fail_on_empty_test_suite",
    "no_fail_on_empty_test_suite",
    "stop_on_failure",
    "fail_on_flaky",
    "fail_on_skipped",
    "fail_on_all_issues",
    "jobs",
    "changed",
    "related",
    "last_failed",
    "checks",
    "list",
    "filter",
    "view",
    "executor",
];

#[derive(Debug, Clone, Copy, ValueEnum)]
enum OutputFormat {
    Human,
    Agent,
    Json,
    Markdown,
    Junit,
    Sarif,
    Ndjson,
    Pdf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum ViewChoice {
    Auto,
    Plain,
    Console,
    Map,
    ConsoleFullscreen,
    MapFullscreen,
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
            OutputFormat::Pdf => Format::Pdf,
        }
    }
}

/// `--view`'s value: one of Crucible's views, or a plugin's name (D-050).
#[derive(Debug, Clone, PartialEq, Eq)]
struct ViewArg {
    name: String,
    builtin: Option<ViewChoice>,
}

fn parse_view(value: &str) -> std::result::Result<ViewArg, String> {
    if value.trim().is_empty() {
        return Err("the view is empty".to_string());
    }
    Ok(ViewArg {
        name: value.to_string(),
        builtin: ViewChoice::from_str(value, false).ok(),
    })
}

/// `--report`'s target: Crucible's format of that name, or a report-format
/// plugin's, which replaces it (D-050).
#[derive(Debug, Clone)]
struct ReportTarget {
    name: String,
    format: Option<Format>,
    path: PathBuf,
}

const REPORT_FORMATS: &str = "human, agent, json, markdown, junit, sarif, ndjson, pdf";

fn parse_report_target(value: &str) -> std::result::Result<ReportTarget, String> {
    let Some((format, path)) = value.split_once('=') else {
        return Err("expected FORMAT=PATH, for example junit=target/junit.xml".to_string());
    };

    if path.is_empty() {
        return Err("the report path is empty".to_string());
    }

    if format.is_empty() {
        return Err("the report format is empty".to_string());
    }

    Ok(ReportTarget {
        name: format.to_string(),
        format: OutputFormat::from_str(format, true).ok().map(Format::from),
        path: PathBuf::from(path),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum ExecutorChoice {
    Auto,
    Cargo,
    Nextest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Executor {
    Cargo,
    Nextest,
    /// Each test alone, in Crucible's order (D-047).
    Crucible,
}

impl Executor {
    fn label(self, retries: Option<u32>, shard: Option<(u32, u32)>) -> String {
        let name = match self {
            Self::Cargo => "cargo",
            Self::Nextest => "nextest",
            Self::Crucible => "crucible",
        };

        match (retries, shard) {
            (Some(retries), Some((index, total))) => {
                format!("{name} (retries={retries}, shard={index}/{total})")
            }
            (Some(retries), None) => format!("{name} (retries={retries})"),
            (None, Some((index, total))) => format!("{name} (shard={index}/{total})"),
            (None, None) => name.to_string(),
        }
    }
}

/// The Rust side's command, cargo-crucible's command line as it is: what
/// `cargo crucible` runs, and the bare `cargo-crucible` in a Cargo project.
pub fn main() {
    if let Err(error) = run() {
        eprintln!("crucible: {error:#}");
        std::process::exit(2);
    }
}

fn run() -> Result<()> {
    let args = normalize_args(std::env::args().collect());
    if args.get(1).map(String::as_str) == Some("manual") && args.len() == 2 {
        print!("{}", init::MANUAL);
        return Ok(());
    }
    if args.get(1).map(String::as_str) == Some("extensions") {
        let mut args = args;
        args.remove(1);
        std::process::exit(run_extensions(&std::env::current_dir()?, args)?);
    }
    let cli = Cli::parse_from(args);
    let root = std::env::current_dir()?;
    let format = Format::from(cli.format);

    if cli.manual {
        print!("{}", init::MANUAL);
        return Ok(());
    }

    if cli.init {
        std::process::exit(run_init(&root)?);
    }

    if let Some(shell) = cli.completion {
        print!("{}", completion::script(shell, &Cli::command()));
        return Ok(());
    }

    if cli.doctor {
        let mut report = Report::new("cargo crucible --doctor", crate::report::TOOL);
        report.reproducible = cli.reproducible;
        report.steps = diagnose(&root);
        let mut linked = Step::passed("laravel-rust", Some(0), 0);
        linked.detail = Some(framework::linked());
        report.steps.push(linked);
        emit(&report, format, &cli.reports)?;
        std::process::exit(report.exit_code());
    }

    if cli.rules || cli.explain.is_some() {
        print!("{}", rules_listing(cli.explain.as_deref(), format)?);
        return Ok(());
    }

    let config = Config::load(&root, cli.config.as_deref(), cli.no_config)?;
    expose_meta(&root, &config);

    if cli.list {
        return run_list(&root, format, cli.reproducible, &config);
    }

    if cli.list_tests_json || cli.list_suites || cli.list_groups || cli.todos {
        print!("{}", catalog_listing(&cli, &root, format, &config)?);
        return Ok(());
    }

    // Plugins are read once a name could be one; a name of Crucible's own
    // still works where no Cargo project is (D-050).
    let plugins = if cli.reports.is_empty() && cli.subscribers.is_empty() && cli.view.name == "auto"
    {
        std::collections::BTreeMap::new()
    } else {
        match plugins::load_with(&root, &config) {
            Ok(plugins) => plugins,
            Err(error) if !needs_plugins(&cli) => {
                let _ = error;
                std::collections::BTreeMap::new()
            }
            Err(error) => return Err(error.context("could not read the configured plugins")),
        }
    };
    report_plugins(&cli.reports, &plugins)?;
    let view_plugin =
        plugins::named(&plugins, plugins::Kind::ProgressView, &cli.view.name).cloned();
    let view = match (&view_plugin, cli.view.builtin) {
        (Some(_), _) => ViewChoice::Plain,
        (None, Some(view)) => view,
        (None, None) => anyhow::bail!(
            "unknown view `{}`; supported: auto, plain, console, map, console-fullscreen, map-fullscreen, or a progress-view plugin",
            cli.view.name
        ),
    };
    let mut sinks: Vec<(Rendering, Box<dyn std::io::Write + Send>)> = Vec::new();
    for name in &cli.subscribers {
        let Some(plugin) = plugins::named(&plugins, plugins::Kind::Subscriber, name) else {
            anyhow::bail!(
                "unknown subscriber `{name}`; configure it under [plugins] in crucible.toml (or [package.metadata.crucible.plugins])"
            );
        };
        sinks.push((
            Rendering::Json,
            Box::new(plugins::Sink::spawn(plugin, &root)?),
        ));
    }
    if let Some(plugin) = &view_plugin {
        if cli.watch {
            anyhow::bail!("a progress-view plugin reads one run; leave out --watch");
        }
        if format != Format::Human || cli.teamcity || cli.testdox {
            anyhow::bail!(
                "the progress view `{}` replaces the progress output; leave out --format, --teamcity and --testdox",
                plugin.name
            );
        }
        sinks.push((
            Rendering::Json,
            Box::new(plugins::Sink::spawn(plugin, &root)?),
        ));
    }

    let explicit = matches!(
        view,
        ViewChoice::Console
            | ViewChoice::Map
            | ViewChoice::ConsoleFullscreen
            | ViewChoice::MapFullscreen
    );

    if explicit && format != Format::Human {
        anyhow::bail!("`--view` needs `--format human`");
    }

    let capabilities = Capabilities::detect();

    if explicit && !capabilities.animation {
        eprintln!("crucible: the live view needs an interactive terminal; using the plain report");
    }

    // TeamCity and testdox replace the progress output (D-049).
    let replaced = cli.teamcity || cli.testdox || view_plugin.is_some();
    if replaced && (explicit || format != Format::Human) {
        anyhow::bail!(
            "`--teamcity` and `--testdox` replace the progress output; leave out --view and --format"
        );
    }
    let live =
        !replaced && view != ViewChoice::Plain && format == Format::Human && capabilities.animation;
    let kind = match view {
        ViewChoice::Map | ViewChoice::MapFullscreen => tui::ViewKind::Map,
        _ => tui::ViewKind::Console,
    };
    let requested_fullscreen = matches!(
        view,
        ViewChoice::ConsoleFullscreen | ViewChoice::MapFullscreen
    );
    let fullscreen = if requested_fullscreen && !cfg!(any(unix, windows)) {
        eprintln!("crucible: fullscreen is not supported here; using the inline view");
        false
    } else {
        requested_fullscreen
    };

    if cli.watch {
        if live {
            let report = tui::watch(&cli, &root, &config, capabilities, kind, fullscreen)?;
            emit(&report, format, &cli.reports)?;
            std::process::exit(report.exit_code());
        }

        return watch_loop(&cli, &root, &config, format);
    }

    let log = event_log(&cli, &root, &config, sinks)?;

    if let Some(log) = &log
        && let Ok(mut log) = log.lock()
    {
        log.start(env!("CARGO_PKG_VERSION"));
    }

    let report = if live {
        let worker_cli = cli.clone();
        let worker_root = root.clone();
        let worker_config = config.clone();
        tui::run(
            capabilities,
            kind,
            fullscreen,
            log.clone(),
            move |progress| run_report(&worker_cli, &worker_root, &worker_config, &progress),
        )?
    } else {
        run_report(
            &cli,
            &root,
            &config,
            &Progress::disabled().with_log(log.clone()),
        )?
    };

    if let Some(log) = &log
        && let Ok(mut log) = log.lock()
    {
        log.finish();
        // Close each plugin's input and wait for it, so a view's last line
        // prints before the exit.
        log.close();
    }

    if replaced {
        write_reports(&report, &cli.reports)?;
    } else {
        emit(&report, format, &cli.reports)?;
    }
    std::process::exit(report.exit_code());
}

/// A file a reader writes, its folder made (D-049).
fn create(path: &Path) -> Result<std::fs::File> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("could not create {}", parent.display()))?;
    }
    std::fs::File::create(path).with_context(|| format!("could not write {}", path.display()))
}

/// The readers the command line asks for (D-049).
fn readers(cli: &Cli, root: &Path, config: &Config) -> Result<Vec<Box<dyn readers::Reader>>> {
    let mut found: Vec<Box<dyn readers::Reader>> = Vec::new();

    // Each test's file and line: TeamCity's locationHint, and the section
    // TeamCity and testdox group a test under, as PHP groups by file (D-045).
    let testdox = cli.testdox
        || cli.testdox_text.is_some()
        || cli.testdox_html.is_some()
        || cli.testdox_summary.is_some();
    let locations: std::collections::HashMap<String, (String, usize)> = if cli.teamcity || testdox {
        catalog_tests(root, &[], config)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|test| Some((test.name, (test.file?, test.line?))))
            .collect()
    } else {
        std::collections::HashMap::new()
    };

    if cli.teamcity {
        found.push(Box::new(readers::TeamCity::new(
            Box::new(std::io::stdout()),
            std::process::id().to_string(),
            locations.clone(),
            None,
        )));
    }

    let mut targets = readers::TestDoxTargets::default();
    if cli.testdox {
        targets.text = Some(Box::new(std::io::stdout()));
    }
    if let Some(path) = &cli.testdox_text {
        targets.text = Some(Box::new(create(path)?));
    }
    if let Some(path) = &cli.testdox_html {
        targets.html = Some(Box::new(create(path)?));
    }
    if let Some(path) = &cli.testdox_summary {
        targets.summary = Some(Box::new(create(path)?));
    }
    if targets.text.is_some() || targets.html.is_some() || targets.summary.is_some() {
        found.push(Box::new(
            readers::TestDox::new(targets).with_locations(locations),
        ));
    }

    if let Some(path) = &cli.log_otr {
        found.push(Box::new(readers::Otr::new(
            Box::new(create(path)?),
            crucible_report::host_name(),
            crucible_report::system().to_string(),
        )));
    }

    Ok(found)
}

/// The event-stream targets as one log, or `None` when none was asked for (D-034).
fn event_log(
    cli: &Cli,
    root: &Path,
    config: &Config,
    sinks: Vec<(Rendering, Box<dyn std::io::Write + Send>)>,
) -> Result<Option<SharedLog>> {
    let mut targets = sinks;

    for (rendering, path) in [
        (Rendering::Json, &cli.log_events_json),
        (Rendering::Text, &cli.log_events_text),
        (Rendering::Verbose, &cli.log_events_verbose),
    ] {
        let Some(path) = path else {
            continue;
        };

        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("could not create {}", parent.display()))?;
        }

        let file = std::fs::File::create(path)
            .with_context(|| format!("could not write the event stream to {}", path.display()))?;
        targets.push((rendering, Box::new(file)));
    }

    let readers = readers(cli, root, config)?;
    if targets.is_empty() && readers.is_empty() {
        return Ok(None);
    }

    // Under --reproducible every event carries the source's date (D-041).
    let stamp = cli.reproducible.then(|| {
        std::time::UNIX_EPOCH + Duration::from_secs(reproducible::source_date_epoch().unwrap_or(0))
    });
    let log = EventLog::new(targets, Box::new(std::time::SystemTime::now))
        .with_stamp(stamp)
        .with_readers(readers);
    Ok(Some(std::sync::Arc::new(std::sync::Mutex::new(log))))
}

fn emit(report: &Report, format: Format, reports: &[ReportTarget]) -> Result<()> {
    print!("{}", report.render(format));
    write_reports(report, reports)
}

/// Crucible's own report formats and views, as `extensions` lists them (D-050).
const BUILTIN_REPORT_FORMATS: [(&str, &str); 8] = [
    ("human", "The report for a person"),
    ("agent", "One line per step and finding, for an agent"),
    ("json", "The report as one JSON document"),
    ("markdown", "The report as Markdown"),
    ("junit", "JUnit XML"),
    ("sarif", "SARIF 2.1.0"),
    ("ndjson", "One JSON event per line"),
    ("pdf", "The report as a PDF"),
];
const BUILTIN_VIEWS: [(&str, &str); 6] = [
    ("auto", "The console view on an interactive terminal"),
    ("plain", "The finished report only"),
    ("console", "The phase, the selection and the steps, inline"),
    ("map", "One cell per test, inline"),
    (
        "console-fullscreen",
        "The console view on the alternate screen",
    ),
    ("map-fullscreen", "The map view on the alternate screen"),
];

/// Every check, runner and plugin, and Crucible's own formats and views a
/// plugin of the same name would replace (D-050). `found` says whether a
/// program runs from a directory.
fn extension_entries(
    plugins: &std::collections::BTreeMap<String, plugins::Plugin>,
    checks: &[checks::ExternalCheck],
    runners: &std::collections::BTreeMap<String, String>,
    root: &Path,
    found: &dyn Fn(&str, &Path) -> bool,
) -> Vec<plugins::Entry> {
    let plugin_entry = |plugin: &plugins::Plugin| plugins::Entry {
        kind: plugin.kind.word(),
        key: plugin.name.clone(),
        description: plugin.description.clone().unwrap_or_default(),
        program: Some(plugin.argv[0].clone()),
        available: found(&plugin.argv[0], root),
    };
    let own = |kind: plugins::Kind, (key, description): (&str, &str)| plugins::Entry {
        kind: kind.word(),
        key: key.to_string(),
        description: description.to_string(),
        program: None,
        available: true,
    };

    let mut entries = Vec::new();
    for (kind, builtin) in [
        (plugins::Kind::ReportFormat, &BUILTIN_REPORT_FORMATS[..]),
        (plugins::Kind::Subscriber, &[][..]),
        (plugins::Kind::ProgressView, &BUILTIN_VIEWS[..]),
    ] {
        for &(key, description) in builtin {
            match plugins::named(plugins, kind, key) {
                Some(plugin) => entries.push(plugin_entry(plugin)),
                None => entries.push(own(kind, (key, description))),
            }
        }
        entries.extend(
            plugins
                .values()
                .filter(|plugin| plugin.kind == kind)
                .filter(|plugin| !builtin.iter().any(|(key, _)| *key == plugin.name))
                .map(plugin_entry),
        );
    }
    for check in checks {
        let directory = check
            .working_dir
            .as_ref()
            .map_or_else(|| root.to_path_buf(), |directory| root.join(directory));
        entries.push(plugins::Entry {
            kind: "check",
            key: check.name.clone(),
            description: String::new(),
            program: Some(check.argv[0].clone()),
            available: found(&check.argv[0], &directory),
        });
    }
    for (name, program) in runners {
        entries.push(plugins::Entry {
            kind: "runner",
            key: name.clone(),
            description: String::new(),
            program: Some(program.clone()),
            available: found(program, root),
        });
    }
    entries
}

/// `--init` (D-053): a starter `crucible.toml` in the project root; exit 1
/// when it is already there.
fn run_init(root: &Path) -> Result<i32> {
    let path = root.join(config::FILE);
    if path.exists() {
        println!("A crucible.toml already exists in {}.", root.display());
        return Ok(1);
    }
    std::fs::write(&path, init::starter())
        .with_context(|| format!("could not write {}", path.display()))?;
    println!("Created {}.", path.display());
    Ok(0)
}

/// `cargo crucible extensions [--key NAME] [--format human|json]` (D-050).
#[derive(Debug, Parser)]
#[command(
    name = "cargo crucible extensions",
    about = "List every check, runner and plugin"
)]
struct ExtensionsCli {
    /// Show one entry.
    #[arg(long, value_name = "NAME")]
    key: Option<String>,

    #[arg(long, value_enum, default_value_t = ListingFormat::Human)]
    format: ListingFormat,

    /// Read configuration from FILE instead of crucible.toml.
    #[arg(long, value_name = "FILE", conflicts_with = "no_config")]
    config: Option<PathBuf>,

    /// Ignore crucible.toml, tests/crucible.toml and Cargo metadata configuration.
    #[arg(long, conflicts_with = "config")]
    no_config: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum ListingFormat {
    Human,
    Json,
}

fn run_extensions(root: &Path, args: Vec<String>) -> Result<i32> {
    let cli = ExtensionsCli::parse_from(args);
    let config = Config::load(root, cli.config.as_deref(), cli.no_config)?;
    let plugins =
        plugins::load_with(root, &config).context("could not read the configured plugins")?;
    let checks = load_checks_with(root, &config)?;
    let metadata = command::run(
        root,
        "cargo",
        &["metadata", "--format-version", "1", "--no-deps"].map(str::to_string),
    )?;
    if !metadata.success() {
        anyhow::bail!("{}", failure_detail(&metadata));
    }
    let mut metadata: serde_json::Value =
        serde_json::from_str(&metadata.stdout).context("cargo metadata is not JSON")?;
    config.apply_metadata(&mut metadata);
    let mut runners = std::collections::BTreeMap::new();
    for table in std::iter::once(&metadata["metadata"]).chain(
        metadata["packages"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|package| &package["metadata"]),
    ) {
        for (name, runner) in runners::configured(table)? {
            runners.insert(name, runner.argv[0].clone());
        }
    }
    let path = std::env::var_os("PATH");
    let found =
        |program: &str, directory: &Path| plugins::found(program, directory, path.as_deref());
    let entries = extension_entries(&plugins, &checks, &runners, root, &found);

    let Some(key) = &cli.key else {
        print!(
            "{}",
            match cli.format {
                ListingFormat::Human => plugins::table(&entries),
                ListingFormat::Json => plugins::json(&entries),
            }
        );
        return Ok(0);
    };
    let Some(entry) = entries.iter().find(|entry| &entry.key == key) else {
        println!(
            "\"{key}\" is not a check, a runner, a report format, a subscriber or a progress view."
        );
        return Ok(1);
    };
    print!(
        "{}",
        match cli.format {
            ListingFormat::Human => plugins::detail(entry),
            ListingFormat::Json => plugins::json(std::slice::from_ref(entry)),
        }
    );
    Ok(0)
}

/// Whether a name on the command line is none of Crucible's own (D-050).
fn needs_plugins(cli: &Cli) -> bool {
    !cli.subscribers.is_empty()
        || cli.view.builtin.is_none()
        || cli.reports.iter().any(|target| target.format.is_none())
}

/// Every `--report` names Crucible's format or a report-format plugin.
fn report_plugins(
    reports: &[ReportTarget],
    plugins: &std::collections::BTreeMap<String, plugins::Plugin>,
) -> Result<()> {
    for target in reports {
        if target.format.is_none()
            && plugins::named(plugins, plugins::Kind::ReportFormat, &target.name).is_none()
        {
            anyhow::bail!(
                "unknown report format `{}`; supported: {REPORT_FORMATS}, or a report-format plugin",
                target.name
            );
        }
    }
    Ok(())
}

fn write_reports(report: &Report, reports: &[ReportTarget]) -> Result<()> {
    let root = std::env::current_dir()?;
    let plugins = if reports.is_empty() {
        std::collections::BTreeMap::new()
    } else {
        plugins::load(&root).unwrap_or_default()
    };
    report_plugins(reports, &plugins)?;

    for target in reports {
        if let Some(plugin) = plugins::named(&plugins, plugins::Kind::ReportFormat, &target.name) {
            plugins::report(plugin, &root, &report.render(Format::Json), &target.path)?;
            continue;
        }
        let Some(format) = target.format else {
            continue;
        };
        if let Some(parent) = target.path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("could not create {}", parent.display()))?;
        }

        std::fs::write(&target.path, report.render(format))
            .with_context(|| format!("could not write {}", target.path.display()))?;
    }

    Ok(())
}

/// The `--rules` listing, or one rule's line for `--explain` (D-031).
fn rules_listing(explain: Option<&str>, format: Format) -> Result<String> {
    let rules: Vec<(&str, &str)> = match explain {
        Some(rule) => match laravel::RULES.iter().find(|(name, _)| *name == rule) {
            Some(found) => vec![*found],
            None => anyhow::bail!(
                "unknown Laravel rule `{rule}`; known rules: {}",
                laravel::rule_names().join(", ")
            ),
        },
        None => laravel::RULES.to_vec(),
    };

    let mut output = String::new();

    match format {
        Format::Human => {
            for (name, reports) in &rules {
                output.push_str(&format!("{name}  {reports}\n"));
            }
        }
        Format::Agent => {
            for (name, reports) in &rules {
                output.push_str(&format!(
                    "RULE name={} reports=\"{}\"\n",
                    escape(name),
                    escape(reports)
                ));
            }
            output.push_str(&format!("SUMMARY status=passed rules={}\n", rules.len()));
        }
        Format::Json => {
            let rules: Vec<_> = rules
                .iter()
                .map(|(name, reports)| serde_json::json!({ "name": name, "reports": reports }))
                .collect();
            output.push_str(&serde_json::to_string_pretty(
                &serde_json::json!({ "rules": rules }),
            )?);
            output.push('\n');
        }
        other => anyhow::bail!(
            "`--rules` and `--explain` support --format human, agent or json, not `{}`",
            other.name()
        ),
    }

    Ok(output)
}

fn run_list(root: &Path, format: Format, reproducible: bool, config: &Config) -> Result<()> {
    let output = cargo_test_list(root)?;

    if !output.success() {
        let step = Step::failed("list", output.exit_code, failure_detail(&output), 0);
        let mut report = Report::new("cargo crucible --list", crate::report::TOOL);
        report.reproducible = reproducible;
        report.steps.push(step);
        print!("{}", report.render(format));
        std::process::exit(report.exit_code());
    }

    let mut tests = test_names(&output.stdout);

    // The `.crucible.md` test files, listed by rustdoc (D-043).
    let files = markdown_files(root, &[])?;
    if !files.is_empty() {
        let (commands, metadata) =
            markdown_commands(root, &[], files.clone(), None, TestOptions::default())
                .map_err(|step| anyhow::anyhow!(step.detail.unwrap_or_default()))?;
        let rustdoc = std::env::var("RUSTDOC").unwrap_or_else(|_| "rustdoc".to_string());

        for mut args in commands {
            args.push("--test-args".to_string());
            args.push("--list".to_string());
            let listed = command::run(root, &rustdoc, &args)?;
            if !listed.success() {
                anyhow::bail!("{}", failure_detail(&listed));
            }
            tests.extend(test_names(&listed.stdout));
        }

        tests.extend(
            list_runners(root, &metadata, &files, config)?
                .iter()
                .map(RunnerListed::label),
        );
    }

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

    Ok(())
}

/// The test binaries `cargo test --no-run` builds for the packages, all when none.
fn test_artifacts(root: &Path, packages: &[String]) -> Result<Vec<catalog::Artifact>> {
    let mut build = [
        "test",
        "--no-run",
        "--message-format=json-render-diagnostics",
    ]
    .map(str::to_string)
    .to_vec();
    for package in packages {
        build.extend(["-p".to_string(), package.clone()]);
    }
    let built = command::run(root, "cargo", &build)?;
    if !built.success() {
        anyhow::bail!("{}", failure_detail(&built));
    }
    Ok(catalog::artifacts(&built.stdout))
}

/// Every test of the workspace, or of `packages`, with its id, file and line (D-045).
fn catalog_tests(root: &Path, packages: &[String], config: &Config) -> Result<Vec<catalog::Test>> {
    let canonical = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let selected = |package: &String| packages.is_empty() || packages.contains(package);
    let members = selection::package_directories(root)?
        .into_iter()
        .map(|(directory, name)| (name, directory))
        .collect::<std::collections::BTreeMap<_, _>>();
    let words = |args: &[&str]| args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>();
    let listed = |directory: &Path, program: &str, args: &[String]| -> Result<Vec<String>> {
        let output = command::run(directory, program, args)?;
        if !output.success() {
            anyhow::bail!("{}", failure_detail(&output));
        }
        Ok(catalog::terse(&output.stdout))
    };

    let mut tests = Vec::new();
    let mut libraries = Vec::new();
    for artifact in test_artifacts(root, packages)? {
        let Some(directory) = members.get(&artifact.package) else {
            continue;
        };
        if !selected(&artifact.package) {
            continue;
        }
        if artifact.target == catalog::Target::Lib && !libraries.contains(&artifact.package) {
            libraries.push(artifact.package.clone());
        }
        let program = artifact.executable.display().to_string();
        let list = words(&["--list", "--format", "terse"]);
        let names = listed(directory, &program, &list)?;
        let ignored = listed(directory, &program, &[list, words(&["--ignored"])].concat())?;
        tests.extend(catalog::target_tests(
            &canonical, &artifact, &names, &ignored,
        ));
    }

    // A doctest's file and line are in its name (D-045).
    let place = |directory: &Path, name: &str| {
        catalog::named_location(name).map(|(file, line)| {
            let file = if canonical.join(&file).is_file() {
                file
            } else {
                catalog::relative(&canonical, &directory.join(&file))
            };
            (file, line)
        })
    };
    for package in libraries {
        let directory = &members[&package];
        let list = words(&[
            "test", "--doc", "-p", &package, "--", "--list", "--format", "terse",
        ]);
        let ignored = listed(
            root,
            "cargo",
            &[list.clone(), words(&["--ignored"])].concat(),
        )?;
        for name in listed(root, "cargo", &list)? {
            let (file, line) = place(directory, &name).unzip();
            tests.push(catalog::Test {
                executable: None,
                package: package.clone(),
                target: catalog::Target::Doc,
                marks: catalog::Marks {
                    ignored: ignored.contains(&name).then(String::new),
                    ..catalog::Marks::default()
                },
                name,
                file,
                line,
            });
        }
    }

    let files = markdown_files(root, packages)?;
    if !files.is_empty() {
        let (commands, metadata) =
            markdown_commands(root, packages, files.clone(), None, TestOptions::default())
                .map_err(|step| anyhow::anyhow!(step.detail.unwrap_or_default()))?;
        let rustdoc = std::env::var("RUSTDOC").unwrap_or_else(|_| "rustdoc".to_string());
        for ((directory, _), mut args) in files.iter().zip(commands) {
            let package = members
                .iter()
                .find(|(_, member)| *member == directory)
                .map(|(name, _)| name.clone())
                .unwrap_or_default();
            args.extend(words(&[
                "--test-args",
                "--list",
                "--test-args",
                "--format=terse",
            ]));
            for name in listed(root, &rustdoc, &args)? {
                let (file, line) = place(directory, &name).unzip();
                tests.push(catalog::Test {
                    executable: None,
                    package: package.clone(),
                    target: catalog::Target::Markdown,
                    name,
                    file,
                    line,
                    marks: catalog::Marks::default(),
                });
            }
        }

        for listed in list_runners(root, &metadata, &files, config)? {
            let package = members
                .iter()
                .find(|(_, member)| **member == listed.directory)
                .map(|(name, _)| name.clone())
                .unwrap_or_default();
            tests.push(catalog::Test {
                executable: None,
                package,
                target: catalog::Target::Runner(listed.runner),
                name: listed.name,
                file: listed.file,
                line: None,
                marks: catalog::Marks::default(),
            });
        }
    }

    Ok(tests)
}

/// The selectors the command line gives (D-046), files read.
fn selector(cli: &Cli, root: &Path, config: &Config) -> Result<catalog::Selector> {
    let canonical = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let lines = |path: &Path| -> Result<Vec<String>> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("could not read {}", path.display()))?;
        Ok(text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(str::to_string)
            .collect())
    };

    let mut ids = cli.run_test_id.clone();
    if let Some(path) = &cli.test_id_filter_file {
        ids.extend(lines(path)?);
    }
    let mut files = Vec::new();
    if let Some(path) = &cli.test_files_file {
        for file in lines(path)? {
            let file = file.strip_prefix("./").unwrap_or(&file).to_string();
            let file = Path::new(&file);
            let file = if file.is_absolute() {
                file.canonicalize().unwrap_or_else(|_| file.to_path_buf())
            } else {
                canonical.join(file)
            };
            files.push(catalog::relative(&canonical, &file));
        }
    }

    let mut selector = catalog::Selector {
        suites: cli.testsuite.clone(),
        exclude_suites: cli.exclude_testsuite.clone(),
        groups: cli.group.clone(),
        exclude_groups: cli.exclude_group.clone(),
        ids,
        files,
        filter: cli.filter.clone(),
        runners: Vec::new(),
    };
    if selector.is_active() || cli.list_suites {
        let metadata = command::run(
            root,
            "cargo",
            &["metadata", "--format-version", "1"].map(str::to_string),
        )?;
        if !metadata.success() {
            anyhow::bail!("{}", failure_detail(&metadata));
        }
        let metadata = config.overlay_metadata(&metadata.stdout)?;
        selector.runners = runners::names(&metadata)?;
    }
    Ok(selector)
}

/// `--list-tests-json`, `--list-suites`, `--list-groups` and `--todos` (D-045, D-046).
fn catalog_listing(cli: &Cli, root: &Path, format: Format, config: &Config) -> Result<String> {
    let selector = selector(cli, root, config)?;
    let tests = catalog_tests(root, &[], config)?;
    let tests = if selector.is_active() {
        selector
            .select(&tests)
            .map_err(|error| anyhow::anyhow!(error))?
            .tests
    } else {
        tests
    };

    if cli.list_tests_json {
        return Ok(catalog::listing_json(&tests));
    }

    let rows: Vec<(String, Vec<(&str, String)>)> = if cli.list_suites {
        let mut suites = tests
            .iter()
            .map(|test| test.target.suite())
            .collect::<Vec<_>>();
        suites.extend(selector.runners.iter().cloned());
        suites.sort();
        suites.dedup();
        suites
            .into_iter()
            .map(|suite| (suite, Vec::new()))
            .collect()
    } else if cli.list_groups {
        let mut groups = tests
            .iter()
            .flat_map(|test| test.marks.groups.iter().cloned())
            .collect::<Vec<_>>();
        groups.sort();
        groups.dedup();
        groups
            .into_iter()
            .map(|group| (group, Vec::new()))
            .collect()
    } else {
        tests
            .iter()
            .filter(|test| test.is_todo())
            .filter(|test| cli.assignee.is_none() || test.marks.assignee == cli.assignee)
            .filter(|test| cli.issue.is_none() || test.marks.issue == cli.issue)
            .map(|test| {
                let mut fields = Vec::new();
                if let (Some(file), Some(line)) = (&test.file, test.line) {
                    fields.push(("at", format!("{file}:{line}")));
                }
                if let Some(reason) = test
                    .marks
                    .ignored
                    .as_ref()
                    .filter(|reason| !reason.is_empty())
                {
                    fields.push(("note", reason.clone()));
                }
                if let Some(assignee) = &test.marks.assignee {
                    fields.push(("assignee", assignee.clone()));
                }
                if let Some(issue) = &test.marks.issue {
                    fields.push(("issue", issue.clone()));
                }
                (test.id(), fields)
            })
            .collect()
    };
    let (noun, key) = if cli.list_suites {
        ("suites", "SUITE")
    } else if cli.list_groups {
        ("groups", "GROUP")
    } else {
        ("todos", "TODO")
    };

    let mut output = String::new();
    match format {
        Format::Human => {
            for (name, fields) in &rows {
                output.push_str(name);
                for (_, value) in fields {
                    output.push_str("  ");
                    output.push_str(value);
                }
                output.push('\n');
            }
        }
        Format::Agent => {
            for (name, fields) in &rows {
                output.push_str(&format!("{key} name={}", escape(name)));
                for (field, value) in fields {
                    output.push_str(&format!(" {field}={}", escape(value)));
                }
                output.push('\n');
            }
            output.push_str(&format!("SUMMARY status=passed {noun}={}\n", rows.len()));
        }
        Format::Json => {
            let rows = rows
                .iter()
                .map(|(name, fields)| {
                    let mut row = serde_json::Map::new();
                    row.insert("name".to_string(), name.clone().into());
                    for (field, value) in fields {
                        row.insert(field.to_string(), value.clone().into());
                    }
                    serde_json::Value::Object(row)
                })
                .collect::<Vec<_>>();
            output.push_str(&serde_json::to_string_pretty(
                &serde_json::json!({ noun: rows }),
            )?);
            output.push('\n');
        }
        other => anyhow::bail!(
            "the listings support --format human, agent or json, not `{}`",
            other.name()
        ),
    }
    Ok(output)
}

/// The tests a `path:line` filter selects (D-045), or `None` when the filter
/// is not a location.
fn located_tests(
    root: &Path,
    filter: Option<&str>,
    config: &Config,
) -> Result<Option<(String, Vec<catalog::Test>)>> {
    let Some((file, line)) = filter.and_then(|filter| catalog::location(root, filter)) else {
        return Ok(None);
    };
    let tests = catalog_tests(root, &[], config)?;
    let selected = catalog::at_line(&tests, &file, line)
        .into_iter()
        .cloned()
        .collect::<Vec<_>>();
    if selected.is_empty() {
        anyhow::bail!("{file}:{line} is above the file's first test, or the file declares none");
    }
    Ok(Some((format!("{file}:{line}"), selected)))
}

fn run_report(cli: &Cli, root: &Path, config: &Config, progress: &Progress) -> Result<Report> {
    progress.phase(Phase::Selecting);

    let mut report = Report::new("cargo crucible", crate::report::TOOL);
    report.reproducible = cli.reproducible;

    // A configuration that cannot be read is a run that cannot proceed:
    // refused before a test runs, as in PHP (D-059).
    let Some(configured) = configured_checks(root, config, &mut report, progress) else {
        return Ok(report);
    };

    if let Some(reference) = &cli.changed {
        let files = changed_files_since(root, reference)?;
        report.packages = packages_for(root, &files)?;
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
        report.packages = packages_for(root, &files)?;
        report.selection = Some(selection_label("related files", &report.packages));
        report.related = files;
    } else if cli.last_failed {
        let packages = last_failed_packages(config.cache_directory());
        let source = if packages.is_empty() {
            "last failed (no packages recorded)"
        } else {
            "last failed"
        };
        report.selection = Some(selection_label(source, &packages));
        report.packages = packages;
    }

    // A path with a line runs the test declared there (D-045); the selectors
    // run what they select (D-046).
    let selection = if cli.no_tests {
        None
    } else if let Some((label, tests)) = located_tests(root, cli.filter.as_deref(), config)? {
        report.packages = tests.iter().map(|test| test.package.clone()).collect();
        report.packages.sort();
        report.packages.dedup();
        report.selection = Some(selection_label(label, &report.packages));
        Some(catalog::Selection {
            tests,
            runners: Vec::new(),
        })
    } else {
        let selector = selector(cli, root, config)?;
        if selector.is_active() {
            let tests = catalog_tests(root, &report.packages, config)?;
            Some(
                selector
                    .select(&tests)
                    .map_err(|error| anyhow::anyhow!(error))?,
            )
        } else {
            None
        }
    };

    progress.send(Event::Selection(
        report
            .selection
            .clone()
            .unwrap_or_else(|| "whole workspace".to_string()),
    ));

    // An executor that is not installed is missing; the checks still run (D-037).
    let ordered = cli.order_by != order::OrderBy::Default || cli.repeat.is_some();
    if cli.random_order_seed.is_some() && cli.order_by != order::OrderBy::Random {
        anyhow::bail!("--random-order-seed needs --order-by random");
    }
    if ordered && cli.executor != ExecutorChoice::Auto {
        anyhow::bail!(
            "--order-by and --repeat run each test through Crucible's executor; leave --executor out"
        );
    }
    if ordered && cli.shard.is_some() {
        anyhow::bail!("--shard needs cargo nextest, which --order-by and --repeat do not use");
    }
    let executor = if cli.no_tests {
        None
    } else if ordered {
        Some(Executor::Crucible)
    } else {
        match resolve_executor(root, cli.executor) {
            Ok(executor) => Some(executor),
            Err(step) => {
                record(&mut report, progress, step);
                None
            }
        }
    };

    // Libtest gives no test's time on stable: a profile without nextest runs
    // through Crucible's executor (D-048).
    let executor = executor.map(|executor| {
        if cli.profile && executor == Executor::Cargo && cli.shard.is_none() {
            Executor::Crucible
        } else {
            executor
        }
    });

    if let Some(executor) = executor {
        if executor == Executor::Cargo && (cli.retries.is_some() || cli.shard.is_some()) {
            anyhow::bail!(
                "--retries and --shard need cargo nextest; install it or use --executor cargo without them"
            );
        }

        // A random order's seed is printed on every run, so it can be replayed.
        let seed = cli.random_order_seed.unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos() as u64)
                .unwrap_or_default()
        });
        let mut label = executor.label(cli.retries, cli.shard);
        if executor == Executor::Crucible {
            let mut parts = vec![format!("order={:?}", cli.order_by).to_lowercase()];
            if cli.order_by == order::OrderBy::Random {
                parts.push(format!("seed={seed}"));
            }
            if let Some(repeat) = cli.repeat {
                parts.push(format!("repeat={repeat}"));
            }
            if let Some(retries) = cli.retries {
                parts.push(format!("retries={retries}"));
            }
            if cli.profile {
                parts.push("profile".to_string());
            }
            label = format!("crucible ({})", parts.join(", "));
        }
        report.executor = Some(label.clone());
        progress.send(Event::Executor(label));
        progress.phase(Phase::Testing);
        run_tests(
            cli,
            root,
            config,
            &mut report,
            progress,
            executor,
            selection.as_ref(),
            seed,
        );
    }

    let mut checks = if cli.checks.is_empty() && is_laravel_app(root).unwrap_or(false) {
        vec!["laravel".to_string()]
    } else {
        cli.checks.clone()
    };

    checks = with_coverage(checks, wants_coverage(cli));

    progress.phase(Phase::Checking);
    let mut line_hits = None;
    let mut coverage_run = None;

    for check in &checks {
        let started = Instant::now();

        match check.as_str() {
            "laravel" => {
                let duration = started.elapsed().as_millis();

                match analyze_laravel(root, Some(config)) {
                    Ok(analysis) if analysis.findings.is_empty() => {
                        let mut step = Step::passed("laravel", Some(0), duration);
                        step.detail = Some(match analysis.ignored {
                            0 => "no findings".to_string(),
                            ignored => format!("no findings; {ignored} ignored"),
                        });
                        record(&mut report, progress, step);
                    }
                    Ok(analysis) => {
                        let ignored = analysis.ignored;
                        let findings = analysis
                            .findings
                            .into_iter()
                            .map(|finding| Finding {
                                rule: finding.rule.to_string(),
                                file: finding.file.display().to_string(),
                                line: finding.line,
                                message: finding.message,
                                severity: "error".to_string(),
                            })
                            .collect::<Vec<_>>();

                        let detail = if ignored == 0 {
                            format!("{} finding(s)", findings.len())
                        } else {
                            format!("{} finding(s); {ignored} ignored", findings.len())
                        };

                        let mut step = Step::failed("laravel", Some(1), detail, duration);
                        step.findings = findings;
                        record(&mut report, progress, step);
                    }
                    Err(error) => record(
                        &mut report,
                        progress,
                        Step::error("laravel", error.to_string(), duration),
                    ),
                }
            }
            "coverage" => {
                let step = match coverage_mode(root, cli.coverage_branch, cli.coverage_condition) {
                    Ok(mode) => {
                        let reports = CoverageReports {
                            llvm_cov: coverage_reports(cli),
                            clover: clover_reports(cli),
                            reproducible: cli.reproducible,
                            paths: cli.path_coverage,
                        };
                        let step = coverage_step(root, &mode, cli.min, &reports, started);
                        coverage_run = Some(mode);
                        step
                    }
                    Err(message) => Step::missing("coverage", message),
                };

                // The mutants step reads which lines ran from this same run.
                if checks.iter().any(|check| check == "mutants") {
                    line_hits = coverage_run
                        .as_ref()
                        .and_then(|mode| coverage_line_hits(root, mode));
                }

                record(&mut report, progress, step);
            }
            "cpd" | "fmt" | "clippy" | "mutants" | "typecheck" => {
                let since = std::time::SystemTime::now();

                match run_check(
                    root,
                    config,
                    check,
                    cli.changed.as_deref(),
                    &report.packages,
                ) {
                    Ok(output) => {
                        let duration = started.elapsed().as_millis();
                        let score = (check == "mutants")
                            .then(|| mutants_score(root, config, since, line_hits.as_ref()))
                            .flatten();
                        // A `.crucible.md` is code to the duplication check
                        // too (D-043): cpd scans it as the Rust it compiles to.
                        let cpd_ran = matches!(output.exit_code, Some(0 | 1));
                        let markdown_clones = if check == "cpd" && cpd_ran {
                            cpd_markdown(root, cli.changed.as_deref())
                        } else {
                            Ok(Vec::new())
                        };
                        let markdown_clones = match markdown_clones {
                            Ok(clones) => clones,
                            Err(error) => vec![format!("the Markdown scan failed: {error}")],
                        };
                        let summary = match check.as_str() {
                            "cpd" => cpd_summary(&output.stdout)
                                .map(|summary| cpd::with_markdown(summary, &markdown_clones)),
                            "mutants" => score.map(|score| score.detail()),
                            _ => None,
                        };
                        let passed = if check == "mutants" {
                            coverage::mutants_passed(output.exit_code, score.as_ref())
                        } else {
                            output.success() && markdown_clones.is_empty()
                        };

                        // A tool that is not installed is missing, not a failure (D-037).
                        if let Some((subcommand, install)) = check_tool(check)
                            && !output.success()
                            && tool_missing(&output, subcommand)
                        {
                            record(
                                &mut report,
                                progress,
                                Step::missing(check.clone(), missing_tool(subcommand, install)),
                            );
                        } else if passed {
                            let mut step = Step::passed(check.clone(), output.exit_code, duration);
                            step.detail = summary;
                            record(&mut report, progress, step);
                        } else {
                            // The score leads; the tool's own lines still name what it missed.
                            let detail = match (check.as_str(), summary) {
                                ("mutants", Some(score)) => {
                                    format!("{score}\n{}", failure_detail(&output))
                                }
                                (_, Some(summary)) => summary,
                                (_, None) => failure_detail(&output),
                            };
                            record(
                                &mut report,
                                progress,
                                Step::failed(
                                    check.clone(),
                                    // cpd's own code for findings, when only Markdown's are.
                                    if markdown_clones.is_empty() {
                                        output.exit_code
                                    } else {
                                        output.exit_code.map(|code| code.max(1))
                                    },
                                    detail,
                                    duration,
                                ),
                            );
                        }
                    }
                    Err(error) => record(
                        &mut report,
                        progress,
                        Step::error(
                            check.clone(),
                            error.to_string(),
                            started.elapsed().as_millis(),
                        ),
                    ),
                }
            }
            other => record(
                &mut report,
                progress,
                Step::error(
                    format!("check:{other}"),
                    format!(
                        "unknown check `{other}`; supported: cpd, fmt, clippy, coverage, mutants, typecheck, laravel"
                    ),
                    started.elapsed().as_millis(),
                ),
            ),
        }
    }

    run_configured_checks(cli, root, &mut report, progress, configured);

    if cli.no_tests && report.steps.is_empty() {
        anyhow::bail!(
            "`--no-tests` runs checks only; pass --check <name> or configure a check in crucible.toml"
        );
    }

    if !cli.no_tests
        && let Err(error) = update_last_failed(root, config, &report)
    {
        eprintln!("crucible: could not record last-failed state: {error}");
    }

    Ok(report)
}

/// Expose root `crucible.md` frontmatter to Rust test processes as
/// `CRUCIBLE_META_<KEY>` environment variables and a JSON file at
/// `CRUCIBLE_META_FILE` under the cache directory.
fn expose_meta(root: &Path, config: &Config) {
    let legacy = crucible_rules::frontmatter::legacy_declaration_keys(root);
    if !legacy.is_empty() {
        eprintln!(
            "crucible: warning: root crucible.md still has run declaration keys ({}) — move them to crucible.toml; crucible.md is scope/context only",
            legacy.join(", ")
        );
    }
    let Ok(context) = crucible_rules::frontmatter::context_for(root, "") else {
        return;
    };
    if context.is_empty() {
        return;
    }
    let cache = config.cache_directory();
    if std::fs::create_dir_all(cache).is_err() {
        return;
    }
    let file = cache.join("meta.json");
    let Ok(text) = serde_json::to_string_pretty(&serde_json::Value::Object(context.clone())) else {
        return;
    };
    if std::fs::write(&file, text).is_err() {
        return;
    }
    // SAFETY: called once at startup before worker threads are spawned.
    unsafe {
        for (key, value) in crucible_rules::frontmatter::meta_env(&context) {
            std::env::set_var(key, value);
        }
        std::env::set_var("CRUCIBLE_META_FILE", &file);
    }
}

fn record(report: &mut Report, progress: &Progress, step: Step) {
    progress.step(&step);
    report.steps.push(step);
}

/// Each test alone, in the order asked for, `--repeat` times, retried up to
/// `--retries` (D-047). The output is the runs' libtest output, one after
/// another, the tests that passed only on a retry, and each run's time.
fn run_ordered(
    cli: &Cli,
    root: &Path,
    config: &Config,
    progress: &Progress,
    tests: Vec<catalog::Test>,
    seed: u64,
    options: TestOptions<'_>,
) -> Result<OrderedRun> {
    let metadata = command::run(
        root,
        "cargo",
        &["metadata", "--format-version", "1", "--no-deps"].map(str::to_string),
    )?;
    if !metadata.success() {
        anyhow::bail!("{}", failure_detail(&metadata));
    }
    let metadata: serde_json::Value = serde_json::from_str(&metadata.stdout)?;
    let target_directory = PathBuf::from(metadata["target_directory"].as_str().unwrap_or("target"));
    let rustc = |args: &[&str]| -> Result<String> {
        let output = command::run(
            root,
            "rustc",
            &args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>(),
        )?;
        Ok(output.stdout)
    };
    let sysroot = PathBuf::from(rustc(&["--print", "sysroot"])?.trim());
    let host = rustc(&["-vV"])?
        .lines()
        .find_map(|line| line.strip_prefix("host: ").map(str::to_string))
        .unwrap_or_default();
    let package = |name: &str| {
        metadata["packages"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|package| package["name"] == name)
            .cloned()
            .unwrap_or_default()
    };

    let mut history = order::History::load(config.cache_directory());
    let tests = order::order(
        tests
            .into_iter()
            .filter(|test| test.executable.is_some())
            .filter(|test| {
                options
                    .filter
                    .is_none_or(|filter| test.name.contains(filter))
            })
            .filter(|test| {
                !options
                    .skip
                    .iter()
                    .any(|skip| test.name.contains(skip.as_str()))
            })
            .collect(),
        cli.order_by,
        seed,
        &history,
    );
    let mut output = CommandOutput {
        exit_code: Some(0),
        stdout: String::new(),
        stderr: String::new(),
    };
    let mut flaky = Vec::new();
    let mut spent = Vec::new();

    'tests: for test in &tests {
        let Some(executable) = &test.executable else {
            continue;
        };
        let package = package(&test.package);
        let directory = package["manifest_path"]
            .as_str()
            .and_then(|manifest| Path::new(manifest).parent())
            .unwrap_or(root)
            .to_path_buf();
        let env = ordered::cargo_env(
            &package,
            &target_directory,
            &sysroot,
            &host,
            std::env::var_os(if cfg!(target_os = "macos") {
                "DYLD_FALLBACK_LIBRARY_PATH"
            } else if cfg!(windows) {
                "PATH"
            } else {
                "LD_LIBRARY_PATH"
            }),
        );
        let args = ["--exact", &test.name].map(str::to_string);

        for _ in 0..cli.repeat.unwrap_or(1) {
            let mut attempt = 0;
            let mut attempts = 0.0;
            let (ran, outcome, seconds) = loop {
                let started = Instant::now();
                let ran = command::run_with_env(
                    &directory,
                    &executable.display().to_string(),
                    &args,
                    &env,
                )?;
                let seconds = started.elapsed().as_secs_f64();
                attempts += seconds;
                let outcome =
                    if libtest_count(&ran.stdout, &["failed"]).unwrap_or(0) > 0 || !ran.success() {
                        order::Kept::Failed
                    } else if libtest_count(&ran.stdout, &["passed"]).unwrap_or(0) > 0 {
                        order::Kept::Passed
                    } else {
                        order::Kept::Skipped
                    };
                if outcome == order::Kept::Failed && attempt < cli.retries.unwrap_or(0) {
                    attempt += 1;
                    continue;
                }
                break (ran, outcome, seconds);
            };
            let passed_on_retry = attempt > 0 && outcome == order::Kept::Passed;
            // An ignored test ran nothing; the profile lists what ran (D-048).
            if outcome != order::Kept::Skipped {
                spent.push((test.id(), attempts));
            }
            if passed_on_retry {
                flaky.push(test.id());
            }
            history.record(&test.id(), outcome, Some(seconds), passed_on_retry);
            progress.send(Event::TestFinished {
                name: test.name.clone(),
                outcome: match outcome {
                    order::Kept::Passed => Outcome::Passed,
                    order::Kept::Failed => Outcome::Failed,
                    order::Kept::Skipped => Outcome::Skipped,
                },
            });
            if output.success() && !ran.success() {
                output.exit_code = ran.exit_code;
            }
            output.stdout.push_str(&ran.stdout);
            output.stderr.push_str(&ran.stderr);
            if cli.stop_on_failure && outcome == order::Kept::Failed {
                break 'tests;
            }
        }
    }

    history.save(config.cache_directory())?;
    Ok(OrderedRun {
        output,
        flaky,
        spent,
    })
}

/// What Crucible's executor ran (D-047, D-048).
struct OrderedRun {
    /// The runs' libtest output, one after another.
    output: CommandOutput,
    /// The tests that passed only on a retry.
    flaky: Vec<String>,
    /// Each run's time, every attempt counted.
    spent: Vec<(String, f64)>,
}

/// The groups a selection by id runs, one per package and target (D-045).
fn selection_groups(tests: &[catalog::Test]) -> Vec<(String, catalog::Target, Vec<String>)> {
    let mut groups = std::collections::BTreeMap::<_, Vec<String>>::new();
    for test in tests {
        groups
            .entry((test.package.clone(), test.target.clone()))
            .or_default()
            .push(test.name.clone());
    }
    groups
        .into_iter()
        .map(|((package, target), names)| (package, target, names))
        .collect()
}

/// Outputs of runs one after another, as one.
fn merged(outputs: Vec<CommandOutput>) -> CommandOutput {
    let mut merged = CommandOutput {
        exit_code: Some(0),
        stdout: String::new(),
        stderr: String::new(),
    };
    for output in outputs {
        if merged.success() && !output.success() {
            merged.exit_code = output.exit_code;
        }
        merged.stdout.push_str(&output.stdout);
        merged.stderr.push_str(&output.stderr);
    }
    merged
}

#[allow(clippy::too_many_arguments)]
fn run_tests(
    cli: &Cli,
    root: &Path,
    config: &Config,
    report: &mut Report,
    progress: &Progress,
    executor: Executor,
    selection: Option<&catalog::Selection>,
    seed: u64,
) {
    let selected = selection.map(|selection| selection.tests.as_slice());
    let live = progress.is_live();
    let options = TestOptions {
        filter: if selected.is_some() {
            None
        } else {
            cli.filter.as_deref()
        },
        skip: &cli.exclude_filter,
        stop_on_failure: cli.stop_on_failure,
        retries: cli.retries,
        shard: cli.shard,
        test_threads: cli.test_threads,
        jobs: cli.jobs,
        ..TestOptions::default()
    };

    let started = Instant::now();
    type LineParser = Box<dyn FnMut(&str) -> Option<Event>>;

    struct LiveSource {
        args: Vec<String>,
        stream: Stream,
        parser: LineParser,
    }

    let execute = |executor: Executor, packages: &[String], options: TestOptions<'_>| {
        if live {
            let source = match executor {
                Executor::Cargo | Executor::Crucible => LiveSource {
                    args: cargo_test_args(packages, options),
                    stream: Stream::Stdout,
                    parser: Box::new(cargo_event),
                },
                Executor::Nextest => LiveSource {
                    args: nextest_args(packages, options),
                    stream: Stream::Stderr,
                    parser: {
                        let mut stream = NextestStream::new();
                        Box::new(move |line| stream.event(line))
                    },
                },
            };

            let LiveSource {
                args,
                stream: live_stream,
                mut parser,
            } = source;

            run_streaming(root, "cargo", &args, &[], |stream, line| {
                if stream == live_stream
                    && let Some(event) = parser(line)
                {
                    progress.send(event);
                }
            })
        } else {
            match executor {
                Executor::Cargo | Executor::Crucible => cargo_test(root, packages, options),
                Executor::Nextest => cargo_nextest(root, packages, options),
            }
        }
    };

    // A selection by id runs each target's tests; doctests run in the tests
    // step under cargo, in their own step under nextest, which runs none.
    let groups = selected.map(selection_groups).unwrap_or_default();
    let in_tests_step = |target: &catalog::Target| match target {
        catalog::Target::Markdown | catalog::Target::Runner(_) => false,
        catalog::Target::Doc => executor == Executor::Cargo,
        _ => true,
    };
    let mut ordered_flaky = None;
    let mut flaky_ids: Vec<String> = Vec::new();
    let mut spent: Vec<(String, f64)> = Vec::new();
    let test_output = if executor == Executor::Crucible {
        let tests = match selected {
            Some(tests) => Ok(tests.to_vec()),
            None => catalog_tests(root, &report.packages, config),
        };
        tests
            .and_then(|tests| run_ordered(cli, root, config, progress, tests, seed, options))
            .map(|run| {
                ordered_flaky = Some(run.flaky.len());
                flaky_ids = run.flaky;
                spent = run.spent;
                run.output
            })
    } else if selected.is_some() {
        let mut outputs = Vec::new();
        let mut failed = None;
        for (package, target, names) in groups.iter().filter(|(_, target, _)| in_tests_step(target))
        {
            let options = TestOptions {
                target: Some(target),
                names,
                ..options
            };
            match execute(executor, std::slice::from_ref(package), options) {
                Ok(output) => {
                    let stop = cli.stop_on_failure && !output.success();
                    outputs.push(output);
                    if stop {
                        break;
                    }
                }
                Err(error) => {
                    failed = Some(error);
                    break;
                }
            }
        }
        match failed {
            Some(error) => Err(error),
            None => Ok(merged(outputs)),
        }
    } else {
        execute(executor, &report.packages, options)
    };

    // Tests that ran, for the exit policy (D-033); `None` when unknown.
    let mut tests_count = None;
    let mut doctests_count = Some(0);
    let mut tests_ignored = None;
    let mut doctests_ignored = Some(0);
    let mut tests_failed = true;
    let mut flaky = None;

    // A selection with no test in the tests step records none.
    let test_output = match test_output {
        Ok(output)
            if executor != Executor::Crucible
                && selected.is_some()
                && !groups.iter().any(|(_, target, _)| in_tests_step(target)) =>
        {
            tests_count = Some(0);
            tests_ignored = Some(0);
            tests_failed = false;
            let _ = output;
            None
        }
        other => Some(other),
    };

    match test_output {
        None => {}
        Some(Ok(output)) => {
            let duration = started.elapsed().as_millis();
            tests_count = tests_ran(executor, &output);
            if executor != Executor::Nextest {
                tests_ignored = libtest_ignored(&output.stdout);
            }
            tests_failed = !output.success();
            flaky = ordered_flaky.or_else(|| flaky_count(executor, &output));
            // nextest names each test's binary and time: the history keeps them (D-047).
            if executor == Executor::Nextest {
                let mut history = order::History::load(config.cache_directory());
                for ran in ordered::nextest_results(&output.stderr) {
                    history.record(&ran.id, ran.outcome, Some(ran.seconds), ran.flaky);
                    if ran.outcome != order::Kept::Skipped {
                        spent.push((ran.id.clone(), ran.spent));
                    }
                    if ran.flaky {
                        flaky_ids.push(ran.id);
                    }
                }
                let _ = history.save(config.cache_directory());
            }
            // Cargo's results are named by the binary running them (D-054);
            // libtest gives no time on stable, so each keeps its last.
            if executor == Executor::Cargo {
                let packages: Vec<String> = if selected.is_some() {
                    groups
                        .iter()
                        .map(|(package, _, _)| package.clone())
                        .collect()
                } else {
                    report.packages.clone()
                };
                if let Ok(artifacts) = test_artifacts(root, &packages) {
                    let mut history = order::History::load(config.cache_directory());
                    for (id, outcome) in
                        ordered::cargo_results(&output.stdout, &output.stderr, &artifacts)
                    {
                        history.record(&id, outcome, None, false);
                    }
                    let _ = history.save(config.cache_directory());
                }
            }
            let step = if output.success() {
                Step::passed("tests", output.exit_code, duration)
            } else {
                Step::failed(
                    "tests",
                    output.exit_code,
                    tests_failure_detail(executor == Executor::Nextest, &output),
                    duration,
                )
            };
            record(report, progress, step);
        }
        Some(Err(error)) => record(
            report,
            progress,
            Step::error("tests", error.to_string(), started.elapsed().as_millis()),
        ),
    }

    if executor != Executor::Cargo {
        let started = Instant::now();

        if !runs_doctests(cli.stop_on_failure, tests_failed) {
            record(
                report,
                progress,
                Step::skipped("doctests", "the run stopped at the first failure", 0),
            );
        } else if let Some(doc) = selected.map(|_| {
            groups
                .iter()
                .filter(|(_, target, _)| *target == catalog::Target::Doc)
                .collect::<Vec<_>>()
        }) {
            if !doc.is_empty() {
                let outputs = doc
                    .iter()
                    .map(|(package, target, names)| {
                        cargo_doctest(
                            root,
                            std::slice::from_ref(package),
                            TestOptions {
                                target: Some(target),
                                names,
                                ..options
                            },
                        )
                    })
                    .collect::<Result<Vec<_>>>();
                let duration = started.elapsed().as_millis();
                let step = match outputs.map(merged) {
                    Ok(output) => {
                        doctests_count = libtest_ran(&output.stdout);
                        doctests_ignored = libtest_ignored(&output.stdout);
                        if output.success() {
                            Step::passed("doctests", output.exit_code, duration)
                        } else {
                            Step::failed(
                                "doctests",
                                output.exit_code,
                                failure_detail(&output),
                                duration,
                            )
                        }
                    }
                    Err(error) => {
                        doctests_count = None;
                        doctests_ignored = None;
                        Step::error("doctests", error.to_string(), duration)
                    }
                };
                record(report, progress, step);
            }
        } else if !has_doctest_target(root, &report.packages) {
            record(
                report,
                progress,
                Step::skipped("doctests", "no library target to run Rustdoc against", 0),
            );
        } else {
            match cargo_doctest(root, &report.packages, options) {
                Ok(output) => {
                    let duration = started.elapsed().as_millis();
                    doctests_count = libtest_ran(&output.stdout);
                    doctests_ignored = libtest_ignored(&output.stdout);
                    let step = if output.success() {
                        Step::passed("doctests", output.exit_code, duration)
                    } else {
                        Step::failed(
                            "doctests",
                            output.exit_code,
                            failure_detail(&output),
                            duration,
                        )
                    };
                    record(report, progress, step);
                }
                Err(error) => {
                    doctests_count = None;
                    doctests_ignored = None;
                    record(
                        report,
                        progress,
                        Step::error("doctests", error.to_string(), started.elapsed().as_millis()),
                    );
                }
            }
        }
    }

    let markdown_names = groups
        .iter()
        .filter(|(_, target, _)| *target == catalog::Target::Markdown)
        .flat_map(|(_, _, names)| names.iter().cloned())
        .collect::<Vec<_>>();
    let selected_runners = selection.map(|selection| selection.runners.as_slice());
    let (markdown_count, markdown_ignored) = match selected {
        Some(tests) => {
            let documents = tests
                .iter()
                .filter(|test| test.target == catalog::Target::Markdown)
                .filter_map(|test| test.file.clone())
                .collect::<Vec<_>>();
            let options = TestOptions {
                target: Some(&catalog::Target::Markdown),
                names: &markdown_names,
                ..options
            };
            let markdown = Markdown {
                documents: Some(&documents),
                runners: selected_runners,
            };
            run_markdown(
                cli,
                root,
                config,
                report,
                progress,
                options,
                tests_failed,
                markdown,
            )
        }
        None => run_markdown(
            cli,
            root,
            config,
            report,
            progress,
            options,
            tests_failed,
            Markdown::default(),
        ),
    };
    // A runner's tests are selected by suite (D-046), not by id.
    let (sources_count, sources_ignored) = run_report_sources(
        cli,
        root,
        config,
        report,
        progress,
        options,
        tests_failed,
        selected_runners,
    );
    let markdown_count = markdown_count
        .zip(sources_count)
        .map(|(markdown, sources)| markdown + sources);
    let markdown_ignored = markdown_ignored
        .zip(sources_ignored)
        .map(|(markdown, sources)| markdown + sources);

    let ran = tests_count
        .zip(doctests_count)
        .zip(markdown_count)
        .map(|((tests, doctests), markdown)| tests + doctests + markdown);

    let policy = FailOn::from_cli(cli);

    if let Some(step) = empty_suite_step(policy.empty_test_suite, ran) {
        record(report, progress, step);
    }

    if cli.profile
        && let Some(slowest) = ordered::profile(&spent, 10)
    {
        let mut step = Step::passed("profile", None, 0);
        step.detail = Some(slowest.trim_end().to_string());
        record(report, progress, step);
    }

    let history = order::History::load(config.cache_directory());
    let named = flaky_ids
        .iter()
        .map(|id| {
            let runs = history.tests.get(id).map_or(1, |entry| entry.flaky);
            (id.clone(), runs)
        })
        .collect::<Vec<_>>();
    if let Some(step) = flaky_step(policy.flaky, flaky, &named) {
        record(report, progress, step);
    }

    if policy.skipped {
        // Nextest's run counts ignored and filtered-out tests alike; its
        // listing tells them apart (D-033).
        if executor == Executor::Nextest {
            tests_ignored = cargo_nextest_ignored(root, &report.packages, options)
                .ok()
                .filter(CommandOutput::success)
                .and_then(|output| nextest_ignored(&output.stdout));
        }

        let ignored = tests_ignored
            .zip(doctests_ignored)
            .zip(markdown_ignored)
            .map(|((tests, doctests), markdown)| tests + doctests + markdown);

        if let Some(step) = skipped_step(true, ignored) {
            record(report, progress, step);
        }
    }
}

/// The fail-on options in effect (D-033).
#[derive(Debug, PartialEq, Eq)]
struct FailOn {
    empty_test_suite: bool,
    flaky: bool,
    skipped: bool,
}

impl FailOn {
    fn from_cli(cli: &Cli) -> Self {
        Self {
            // On unless negated; the negation wins over --fail-on-all-issues,
            // which then means everything but that (D-057).
            empty_test_suite: !cli.no_fail_on_empty_test_suite,
            flaky: cli.fail_on_flaky || cli.fail_on_all_issues,
            skipped: cli.fail_on_skipped || cli.fail_on_all_issues,
        }
    }
}

/// Ignored tests over libtest's `test result:` lines (D-033).
fn libtest_ignored(stdout: &str) -> Option<usize> {
    libtest_count(stdout, &["ignored"])
}

/// The sum of the counts libtest's `test result:` lines give for `kinds`, or
/// `None` when there is no such line.
fn libtest_count(stdout: &str, kinds: &[&str]) -> Option<usize> {
    let mut total = None;

    for line in stdout.lines() {
        let Some(result) = line.strip_prefix("test result: ") else {
            continue;
        };

        for part in result.split(';') {
            let mut words = part.split_whitespace().rev();

            if let (Some(kind), Some(count)) = (words.next(), words.next())
                && kinds.contains(&kind)
                && let Ok(count) = count.parse::<usize>()
            {
                *total.get_or_insert(0) += count;
            }
        }
    }

    total
}

/// Selected ignored tests in a `cargo nextest list --run-ignored only` JSON
/// listing: those whose filter matches (D-033).
fn nextest_ignored(json: &str) -> Option<usize> {
    let listing: serde_json::Value = serde_json::from_str(json).ok()?;
    let suites = listing.get("rust-suites")?.as_object()?;

    Some(
        suites
            .values()
            .filter_map(|suite| suite.get("testcases")?.as_object())
            .flat_map(|cases| cases.values())
            .filter(|case| case.pointer("/filter-match/status") == Some(&"matches".into()))
            .count(),
    )
}

/// The `skipped-tests` step when the option is on and a selected test is ignored.
fn skipped_step(fail_on_skipped: bool, ignored: Option<usize>) -> Option<Step> {
    if !fail_on_skipped {
        return None;
    }

    match ignored {
        None => Some(Step::error(
            "skipped-tests",
            "could not count the ignored tests (--fail-on-skipped)",
            0,
        )),
        Some(0) => None,
        Some(ignored) => {
            let (tests, are) = if ignored == 1 {
                ("test", "is")
            } else {
                ("tests", "are")
            };
            Some(Step::failed(
                "skipped-tests",
                None,
                format!("{ignored} selected {tests} {are} ignored (--fail-on-skipped)"),
                0,
            ))
        }
    }
}

/// Tests that passed only on retry, from nextest's `Summary` line; cargo has
/// no retries (D-033).
fn flaky_count(executor: Executor, output: &CommandOutput) -> Option<usize> {
    if executor != Executor::Nextest {
        return None;
    }

    // `Summary [...] 3 tests run: 3 passed (1 slow, 1 flaky), 1 failed`
    let line = output
        .stderr
        .lines()
        .find(|line| line.trim_start().starts_with("Summary ["))?;
    let flaky = line
        .split(['(', ')', ','])
        .filter_map(|part| part.trim().strip_suffix(" flaky"))
        .find_map(|count| count.parse().ok())
        .unwrap_or(0);

    Some(flaky)
}

/// The `flaky` step when the option is on and a test passed only on retry.
fn flaky_step(fail_on_flaky: bool, flaky: Option<usize>, named: &[(String, u32)]) -> Option<Step> {
    let flaky = flaky.filter(|flaky| *flaky > 0)?;
    if !fail_on_flaky && named.is_empty() {
        return None;
    }
    let tests = if flaky == 1 { "test" } else { "tests" };
    let policy = if fail_on_flaky {
        " (--fail-on-flaky)"
    } else {
        ""
    };
    let mut detail = format!("{flaky} {tests} passed only on retry{policy}");
    // Each named with the runs it has been flaky in, from the history (D-047).
    if !named.is_empty() {
        let names = named
            .iter()
            .map(|(id, runs)| {
                let plural = if *runs == 1 { "run" } else { "runs" };
                format!("{id} (flaky in {runs} {plural})")
            })
            .collect::<Vec<_>>();
        detail.push_str(": ");
        detail.push_str(&names.join(", "));
    }

    Some(if fail_on_flaky {
        Step::failed("flaky", None, detail, 0)
    } else {
        let mut step = Step::passed("flaky", None, 0);
        step.detail = Some(detail);
        step
    })
}

/// Passed plus failed tests in the tests step's output; `None` when the
/// output does not say (D-033).
fn tests_ran(executor: Executor, output: &CommandOutput) -> Option<usize> {
    match executor {
        Executor::Cargo | Executor::Crucible => libtest_ran(&output.stdout),
        Executor::Nextest => nextest_ran(&output.stderr),
    }
}

/// Passed plus failed tests over libtest's `test result:` lines, one per test
/// binary and doctest crate. Libtest prints them unindented on cargo's stdout.
fn libtest_ran(stdout: &str) -> Option<usize> {
    libtest_count(stdout, &["passed", "failed"])
}

/// The `N` of nextest's `Summary [...] N tests run:`, or of `N/M tests run:`
/// when a failure stopped the run early, over every run in `stderr`.
fn nextest_ran(stderr: &str) -> Option<usize> {
    // A selection by id runs nextest once per target (D-045): the runs add up.
    let mut total = None;
    for line in stderr
        .lines()
        .filter(|line| line.trim_start().starts_with("Summary ["))
    {
        let Some((_, after)) = line.split_once("] ") else {
            continue;
        };
        if let Some(ran) = after
            .split_whitespace()
            .next()
            .and_then(|count| count.split('/').next())
            .and_then(|ran| ran.parse::<usize>().ok())
        {
            *total.get_or_insert(0) += ran;
        }
    }
    total
}

/// Whether the nextest doctest step runs after the tests step (D-033).
/// The selected packages' `.crucible.md` test files, each with its package's directory (D-043).
fn markdown_files(root: &Path, packages: &[String]) -> Result<Vec<(PathBuf, PathBuf)>> {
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
fn markdown_commands(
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

    let commands = files
        .into_iter()
        .map(|(directory, file)| {
            let package = crates
                .iter()
                .find(|(manifest, _)| {
                    manifest
                        .canonicalize()
                        .unwrap_or_else(|_| manifest.to_path_buf())
                        == directory
                })
                .map(|(_, crates)| crates.clone())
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
struct RunnerListed {
    runner: String,
    directory: PathBuf,
    name: String,
    file: Option<String>,
}

impl RunnerListed {
    fn label(&self) -> String {
        format!(
            "{} - {}",
            self.file.as_deref().unwrap_or(&self.runner),
            self.name
        )
    }
}

/// What of the Markdown a selection runs (D-045, D-046); `None` is all.
#[derive(Clone, Copy, Default)]
struct Markdown<'a> {
    documents: Option<&'a [String]>,
    runners: Option<&'a [String]>,
}

/// A folder of the run's own for the result files runners write (D-044).
fn runner_folder() -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    std::env::temp_dir().join(format!("crucible-runners-{}-{nanos}", std::process::id()))
}

/// The tests each runner with a `list` argv lists (D-044): a stdin runner
/// for each document holding its blocks, a report source once.
fn list_runners(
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

        for (directory, file) in files {
            let markdown = std::fs::read_to_string(file)?;
            let document = file.strip_prefix(&canonical).unwrap_or(file);
            for runner in runners::for_package(metadata, directory)? {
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
        for (directory, runner) in runners::report_sources(metadata, &canonical, &directories)? {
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
fn invoke(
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
enum Label<'a> {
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
struct RunnerTotals {
    ran: usize,
    skipped: usize,
    failures: Vec<String>,
    exit_code: Option<i32>,
}

/// Run one runner, `input` piped in when it takes standard input, and fold
/// its result into `totals`, each test named after `label`.
#[allow(clippy::too_many_arguments)]
fn fold_runner(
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
fn run_runners(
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
        for (directory, file) in files {
            let runners = runners::for_package(metadata, directory)?;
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
fn run_report_sources(
    cli: &Cli,
    root: &Path,
    config: &Config,
    report: &mut Report,
    progress: &Progress,
    options: TestOptions<'_>,
    tests_failed: bool,
    only: Option<&[String]>,
) -> (Option<usize>, Option<usize>) {
    let started = Instant::now();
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
fn cpd_sources(root: &Path) -> Vec<String> {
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
fn cpd_markdown(root: &Path, changed: Option<&str>) -> Result<Vec<String>> {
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
fn run_markdown(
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

fn runs_doctests(stop_on_failure: bool, tests_failed: bool) -> bool {
    !(stop_on_failure && tests_failed)
}

/// The `empty-test-suite` step when no test ran, unless the run was told to
/// pass that (D-057).
fn empty_suite_step(fail_on_empty: bool, ran: Option<usize>) -> Option<Step> {
    (fail_on_empty && ran == Some(0)).then(|| {
        Step::failed(
            "empty-test-suite",
            None,
            "the run ran no test; --no-fail-on-empty-test-suite passes it",
            0,
        )
    })
}

/// The checks configured in Cargo metadata, or `None` after a `config` error
/// step when the metadata cannot be read or holds an invalid check (D-059).
fn configured_checks(
    root: &Path,
    config: &Config,
    report: &mut Report,
    progress: &Progress,
) -> Option<Vec<checks::ExternalCheck>> {
    load_checks_with(root, config)
        .map_err(|error| {
            record(
                report,
                progress,
                Step::error("config", error.to_string(), 0),
            );
        })
        .ok()
}

fn run_configured_checks(
    cli: &Cli,
    root: &Path,
    report: &mut Report,
    progress: &Progress,
    checks: Vec<checks::ExternalCheck>,
) {
    let mut env = vec![
        ("CRUCIBLE_ROOT".to_string(), root.display().to_string()),
        (
            "CRUCIBLE_PACKAGES".to_string(),
            serde_json::to_string(&report.packages).unwrap_or_else(|_| "[]".to_string()),
        ),
        (
            "CRUCIBLE_CHANGED_FILES".to_string(),
            serde_json::to_string(&report.changed).unwrap_or_else(|_| "[]".to_string()),
        ),
        (
            "CRUCIBLE_RELATED_FILES".to_string(),
            serde_json::to_string(&report.related).unwrap_or_else(|_| "[]".to_string()),
        ),
    ];

    if let Some(reference) = &cli.changed {
        env.push(("CRUCIBLE_CHANGED_REF".to_string(), reference.clone()));
    }

    for check in checks {
        let started = Instant::now();
        let timeout = check.timeout.map(Duration::from_secs);
        let mut argv = check.argv;
        if check.changed
            && let Some(reference) = &cli.changed
        {
            argv.push(format!("--changed={reference}"));
        }

        let Some(program) = argv.first() else {
            record(
                report,
                progress,
                Step::error(check.name, "configured check has an empty argv", 0),
            );
            continue;
        };

        let directory = match &check.working_dir {
            Some(working_dir) => root.join(working_dir),
            None => root.to_path_buf(),
        };

        let output = match run_with_env_timeout(&directory, program, &argv[1..], &env, timeout) {
            Ok(output) => output,
            Err(error) => {
                record(
                    report,
                    progress,
                    Step::error(check.name, error.to_string(), started.elapsed().as_millis()),
                );
                continue;
            }
        };
        let duration = started.elapsed().as_millis();

        match check.format {
            CheckFormat::Exit => {
                if output.success() {
                    record(
                        report,
                        progress,
                        Step::passed(check.name, output.exit_code, duration),
                    );
                } else {
                    record(
                        report,
                        progress,
                        Step::failed(
                            check.name,
                            output.exit_code,
                            failure_detail(&output),
                            duration,
                        ),
                    );
                }
            }
            CheckFormat::CpdJson => {
                let summary = cpd_summary(&output.stdout);

                if output.success() {
                    if let Some(summary) = summary {
                        let mut step = Step::passed(check.name, output.exit_code, duration);
                        step.detail = Some(summary);
                        record(report, progress, step);
                    } else {
                        record(
                            report,
                            progress,
                            Step::error(
                                check.name,
                                "expected a cpd schema_version 1 JSON document",
                                duration,
                            ),
                        );
                    }
                } else {
                    record(
                        report,
                        progress,
                        Step::failed(
                            check.name,
                            output.exit_code,
                            summary.unwrap_or_else(|| failure_detail(&output)),
                            duration,
                        ),
                    );
                }
            }
            CheckFormat::CrucibleJson => {
                let findings = summarize_crucible_json(&output.stdout);

                if output.success() {
                    match findings {
                        Some(findings) if findings.is_empty() => {
                            let mut step = Step::passed(check.name, output.exit_code, duration);
                            step.detail = Some("no findings".to_string());
                            record(report, progress, step);
                        }
                        Some(findings) => {
                            let mut step = Step::failed(
                                check.name,
                                output.exit_code,
                                format!("{} finding(s)", findings.len()),
                                duration,
                            );
                            step.findings = findings;
                            record(report, progress, step);
                        }
                        None => record(
                            report,
                            progress,
                            Step::error(
                                check.name,
                                "expected a crucible-json schema_version 1 document",
                                duration,
                            ),
                        ),
                    }
                } else {
                    match findings {
                        Some(findings) => {
                            let mut step = Step::failed(
                                check.name,
                                output.exit_code,
                                format!("{} finding(s)", findings.len()),
                                duration,
                            );
                            step.findings = findings;
                            record(report, progress, step);
                        }
                        None => record(
                            report,
                            progress,
                            Step::failed(
                                check.name,
                                output.exit_code,
                                failure_detail(&output),
                                duration,
                            ),
                        ),
                    }
                }
            }
        }
    }
}

fn watch_loop(cli: &Cli, root: &Path, config: &Config, format: Format) -> Result<()> {
    if format == Format::Pdf {
        anyhow::bail!(
            "--watch does not stream PDF; use human, agent, json, markdown, junit, sarif or ndjson"
        );
    }

    let mut observed = snapshot(root)?;

    loop {
        match run_report(cli, root, config, &Progress::disabled()) {
            Ok(report) => {
                let rendered = report.render(format);
                print!("{rendered}");
                if !rendered.ends_with('\n') {
                    println!();
                }
                if let Err(error) = write_reports(&report, &cli.reports) {
                    eprintln!("crucible: {error:#}");
                }
            }
            Err(error) => eprintln!("crucible: {error:#}"),
        }

        eprintln!("watching for changes (Ctrl-C to stop)");

        loop {
            sleep(Duration::from_millis(700));
            let next = snapshot(root)?;

            if next != observed {
                observed = next;
                break;
            }
        }

        eprintln!("\nchange detected; running again");
    }
}

fn selection_label(source: impl Into<String>, packages: &[String]) -> String {
    let source = source.into();

    if packages.is_empty() {
        format!("{source}; whole workspace")
    } else {
        source
    }
}

fn update_last_failed(root: &Path, config: &Config, report: &Report) -> Result<()> {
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
fn with_coverage(mut checks: Vec<String>, asked: bool) -> Vec<String> {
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
fn wants_coverage(cli: &Cli) -> bool {
    cli.min.is_some()
        || cli.coverage_branch
        || cli.coverage_condition
        || cli.path_coverage
        || !coverage_reports(cli).is_empty()
        || !clover_reports(cli).is_empty()
}

/// A coverage document Crucible writes itself from llvm-cov's lines.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Document {
    Clover,
    OpenClover,
    Crap4j,
    /// A directory: `index.xml` and a document per source file (D-051).
    Xml,
}

/// The coverage documents Crucible writes itself (D-039, D-040).
fn clover_reports(cli: &Cli) -> Vec<(PathBuf, Document)> {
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
fn coverage_reports(cli: &Cli) -> Vec<Vec<String>> {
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
fn undate_llvm_cov(root: &Path, report: &[String]) -> Result<()> {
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
struct CoverageReports {
    llvm_cov: Vec<Vec<String>>,
    clover: Vec<(PathBuf, Document)>,
    /// `--reproducible`: the documents carry the source's date (D-041).
    reproducible: bool,
    /// `--path-coverage`: the instrumented copy's run follows (D-060).
    paths: bool,
}

/// Write Crucible's own coverage documents from the last instrumented run
/// (D-039, D-040).
fn write_clover(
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
fn coverage_step(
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
fn coverage_line_hits(root: &Path, mode: &CoverageMode) -> Option<coverage::LineHits> {
    let output = cargo_llvm_cov_report(root, mode, &["--lcov"]).ok()?;

    if !output.success() {
        return None;
    }

    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    Some(coverage::line_hits(&output.stdout, &root))
}

/// The mutation score of this run's `mutants.out/outcomes.json`; a file left
/// by an earlier run is not read (D-035).
fn mutants_score(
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

fn run_check(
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
fn resolve_executor(root: &Path, choice: ExecutorChoice) -> std::result::Result<Executor, Step> {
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

fn parse_shard(value: &str) -> Result<(u32, u32), String> {
    let (index, total) = value
        .split_once('/')
        .ok_or_else(|| "expected M/N, for example 1/4".to_string())?;
    let index = index
        .parse::<u32>()
        .map_err(|_| "M must be a positive integer".to_string())?;
    let total = total
        .parse::<u32>()
        .map_err(|_| "N must be a positive integer".to_string())?;

    if index == 0 || total == 0 || index > total {
        return Err("expected 1 <= M <= N".to_string());
    }

    Ok((index, total))
}

fn parse_percent(value: &str) -> std::result::Result<f64, String> {
    match value.parse::<f64>() {
        Ok(percent) if (0.0..=100.0).contains(&percent) => Ok(percent),
        _ => Err("expected a percentage from 0 to 100".to_string()),
    }
}

fn parse_positive(value: &str) -> std::result::Result<u32, String> {
    match value.parse::<u32>() {
        Ok(number) if number > 0 => Ok(number),
        _ => Err("expected a positive integer".to_string()),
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

    /// A virtual workspace with one member, `app`, and a configured check
    /// that runs `cargo pkgid`: it fails in the virtual root (exit 101) and
    /// passes inside `app`, so its outcome says where it ran.
    fn pkgid_workspace(working_dir: &str) -> tempfile::TempDir {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = directory.path();
        std::fs::create_dir_all(root.join("app/src")).expect("app");
        std::fs::write(
            root.join("Cargo.toml"),
            format!(
                "[workspace]\nmembers = [\"app\"]\nresolver = \"3\"\n\n\
                 [workspace.metadata.crucible.checks.pkgid]\n\
                 argv = [\"cargo\", \"pkgid\"]\nworking_dir = \"{working_dir}\"\n"
            ),
        )
        .expect("workspace manifest");
        std::fs::write(
            root.join("app/Cargo.toml"),
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )
        .expect("package manifest");
        std::fs::write(root.join("app/src/lib.rs"), "pub fn one() {}\n").expect("source");
        let lockfile = std::process::Command::new("cargo")
            .arg("generate-lockfile")
            .current_dir(root)
            .status()
            .expect("cargo generate-lockfile");
        assert!(lockfile.success());
        directory
    }

    fn configured_steps(root: &Path) -> Vec<Step> {
        let cli = Cli::try_parse_from(["cargo-crucible", "--no-tests"]).expect("cli");
        let config = Config::load(root, None, false).expect("config");
        let mut report = Report::new("cargo crucible", crate::report::TOOL);
        if let Some(checks) = configured_checks(root, &config, &mut report, &Progress::disabled()) {
            run_configured_checks(&cli, root, &mut report, &Progress::disabled(), checks);
        }
        report.steps
    }

    #[test]
    fn nextest_runs_one_after_another_add_up() {
        let stderr = "     Summary [   0.014s] 1 test run: 1 passed, 2 skipped\n     Summary [   0.020s] 3 tests run: 3 passed, 0 skipped\n";
        assert_eq!(Some(4), nextest_ran(stderr));
        assert_eq!(None, nextest_ran("no summary"));
    }

    #[test]
    fn rules_lists_every_laravel_rule_with_what_it_reports() {
        let human = rules_listing(None, Format::Human).expect("human");
        assert_eq!(laravel::RULES.len(), human.lines().count(), "{human}");
        assert!(human.contains("view-missing  a `view(\"name\")` string with no matching file"));

        let agent = rules_listing(None, Format::Agent).expect("agent");
        assert!(agent.contains("RULE name=orphan-module reports=\"a `.rs` file under `src/`"));
        assert!(agent.ends_with(&format!(
            "SUMMARY status=passed rules={}\n",
            laravel::RULES.len()
        )));

        let json: serde_json::Value =
            serde_json::from_str(&rules_listing(None, Format::Json).expect("json")).expect("parse");
        assert_eq!(
            laravel::RULES.len(),
            json["rules"].as_array().expect("rules").len()
        );
        assert_eq!("duplicate-command", json["rules"][0]["name"]);
    }

    #[test]
    fn explain_prints_one_rule_and_rejects_an_unknown_one() {
        assert_eq!(
            "route-handler  a route handler that is not a function in the project\n",
            rules_listing(Some("route-handler"), Format::Human).expect("known")
        );

        let error = rules_listing(Some("route-handlr"), Format::Human)
            .expect_err("unknown")
            .to_string();
        assert!(
            error.contains("unknown Laravel rule `route-handlr`"),
            "{error}"
        );
        assert!(error.contains("view-missing"), "{error}");

        assert!(rules_listing(None, Format::Markdown).is_err());
    }

    fn finished(exit_code: i32, stdout: &str, stderr: &str) -> CommandOutput {
        CommandOutput {
            exit_code: Some(exit_code),
            stdout: stdout.to_string(),
            stderr: stderr.to_string(),
        }
    }

    #[test]
    fn cargo_counts_the_tests_libtest_ran() {
        // Each expectation is the capture's `test result:` lines: passed + failed.
        for (capture, ran) in [
            (include_str!("../tests/fixtures/cargo/no-match.txt"), 0),
            (include_str!("../tests/fixtures/cargo/only-ignored.txt"), 0),
            (include_str!("../tests/fixtures/cargo/one-passed.txt"), 1),
            (include_str!("../tests/fixtures/cargo/doctest-only.txt"), 1),
        ] {
            assert_eq!(
                Some(ran),
                tests_ran(Executor::Cargo, &finished(0, capture, ""))
            );
            assert_eq!(Some(ran), libtest_ran(capture));
        }
    }

    #[test]
    fn nextest_counts_the_tests_its_summary_ran() {
        // `0 tests run`, `1/4 tests run` (stopped early), `4 tests run`
        for (capture, ran) in [
            (include_str!("../tests/fixtures/nextest/no-tests.txt"), 0),
            (include_str!("../tests/fixtures/nextest/fail-fast.txt"), 1),
            (include_str!("../tests/fixtures/nextest/default.txt"), 4),
        ] {
            assert_eq!(
                Some(ran),
                tests_ran(Executor::Nextest, &finished(0, "", capture))
            );
        }
    }

    #[test]
    fn an_empty_run_fails_unless_told_to_pass() {
        let step = empty_suite_step(true, Some(0)).expect("a step");
        assert_eq!("empty-test-suite", step.name);
        assert_eq!(report::Outcome::Failed, step.outcome);

        assert!(empty_suite_step(false, Some(0)).is_none());
        assert!(empty_suite_step(true, Some(3)).is_none());
        assert!(empty_suite_step(true, None).is_none());

        let policy = |args: &[&str]| {
            let cli = Cli::try_parse_from([&["cargo-crucible"], args].concat()).expect("cli");
            FailOn::from_cli(&cli).empty_test_suite
        };
        assert!(policy(&[]));
        assert!(policy(&["--fail-on-empty-test-suite"]));
        assert!(!policy(&["--no-fail-on-empty-test-suite"]));
        assert!(!policy(&["--do-not-fail-on-empty-test-suite"]));
        assert!(!policy(&[
            "--fail-on-all-issues",
            "--no-fail-on-empty-test-suite"
        ]));
        assert!(
            Cli::try_parse_from([
                "cargo-crucible",
                "--fail-on-empty-test-suite",
                "--no-fail-on-empty-test-suite"
            ])
            .is_err()
        );
    }

    #[test]
    fn nextest_counts_the_flaky_tests_in_its_summary() {
        // `2 passed (1 flaky)`, exit 0; `3 passed (1 slow, 1 flaky), 1 failed`; `2 passed (1 slow)`
        for (capture, flaky) in [
            (include_str!("../tests/fixtures/nextest/flaky.txt"), 1),
            (include_str!("../tests/fixtures/nextest/retries.txt"), 1),
            (include_str!("../tests/fixtures/nextest/default.txt"), 0),
        ] {
            let output = finished(0, "", capture);
            assert_eq!(Some(flaky), flaky_count(Executor::Nextest, &output));
        }

        let cargo = finished(
            0,
            include_str!("../tests/fixtures/cargo/one-passed.txt"),
            "",
        );
        assert_eq!(None, flaky_count(Executor::Cargo, &cargo));
    }

    #[test]
    fn a_flaky_run_fails_only_with_the_option() {
        let step = flaky_step(true, Some(1), &[]).expect("a step");
        assert_eq!("flaky", step.name);
        assert_eq!(report::Outcome::Failed, step.outcome);
        assert_eq!(
            Some("1 test passed only on retry (--fail-on-flaky)"),
            step.detail.as_deref()
        );

        assert!(flaky_step(true, Some(0), &[]).is_none());
        assert!(flaky_step(true, None, &[]).is_none());
        assert!(flaky_step(false, Some(1), &[]).is_none());
    }

    #[test]
    fn the_tests_that_passed_only_on_retry_are_listed_with_their_runs() {
        let named = [
            ("app/test:flaky::sometimes".to_string(), 3),
            ("app/lib::tests::net".to_string(), 1),
        ];

        let step = flaky_step(false, Some(2), &named).expect("a step");
        assert_eq!(report::Outcome::Passed, step.outcome);
        assert_eq!(
            Some(
                "2 tests passed only on retry: app/test:flaky::sometimes (flaky in 3 runs), app/lib::tests::net (flaky in 1 run)"
            ),
            step.detail.as_deref()
        );

        let step = flaky_step(true, Some(2), &named).expect("a step");
        assert_eq!(report::Outcome::Failed, step.outcome);
        assert_eq!(
            Some(
                "2 tests passed only on retry (--fail-on-flaky): app/test:flaky::sometimes (flaky in 3 runs), app/lib::tests::net (flaky in 1 run)"
            ),
            step.detail.as_deref()
        );
    }

    #[test]
    fn ignored_tests_are_counted_from_each_executors_own_output() {
        // `cargo test -- alpha`: one ignored test and one ignored doctest.
        let cargo = include_str!("../tests/fixtures/skipped/cargo-test.stdout");
        assert_eq!(Some(2), libtest_ignored(cargo));
        assert_eq!(None, libtest_ignored("no result line"));

        // `cargo nextest list --run-ignored only alpha`: only alpha_ignored matches.
        let listing = include_str!("../tests/fixtures/skipped/nextest-list.json");
        assert_eq!(Some(1), nextest_ignored(listing));
        assert_eq!(None, nextest_ignored("not json"));
    }

    #[test]
    fn a_selected_ignored_test_fails_only_with_the_option() {
        let step = skipped_step(true, Some(2)).expect("a step");
        assert_eq!("skipped-tests", step.name);
        assert_eq!(report::Outcome::Failed, step.outcome);
        assert_eq!(
            Some("2 selected tests are ignored (--fail-on-skipped)"),
            step.detail.as_deref()
        );
        assert_eq!(
            Some("1 selected test is ignored (--fail-on-skipped)"),
            skipped_step(true, Some(1))
                .and_then(|step| step.detail)
                .as_deref()
        );

        assert!(skipped_step(false, Some(2)).is_none());
        assert!(skipped_step(true, Some(0)).is_none());
        let unknown = skipped_step(true, None).expect("an unknown count is not a pass");
        assert_eq!(report::Outcome::Error, unknown.outcome);
    }

    #[test]
    fn fail_on_all_issues_turns_on_every_fail_on_option() {
        let all = |args: &[&str]| {
            let cli = Cli::try_parse_from([&["cargo-crucible"], args].concat()).expect("cli");
            FailOn::from_cli(&cli)
        };
        let every = FailOn {
            empty_test_suite: true,
            flaky: true,
            skipped: true,
        };

        assert_eq!(every, all(&["--fail-on-all-issues"]));
        assert_eq!(every, all(&["--fail-on-all-issues", "--fail-on-flaky"]));
        assert_eq!(
            FailOn {
                empty_test_suite: true,
                flaky: true,
                skipped: false,
            },
            all(&["--fail-on-flaky"])
        );
    }

    #[test]
    fn stop_on_failure_skips_the_doctests_after_a_failure() {
        assert!(!runs_doctests(true, true));
        assert!(runs_doctests(true, false));
        assert!(runs_doctests(false, true));
    }

    #[test]
    fn mutants_ask_for_coverage_and_run_after_it() {
        let checks = |names: &[&str]| names.iter().map(|name| name.to_string()).collect();

        assert_eq!(
            checks(&["coverage", "mutants"]),
            with_coverage(checks(&["mutants"]), false)
        );
        assert_eq!(
            checks(&["fmt", "coverage", "mutants"]),
            with_coverage(checks(&["fmt", "mutants", "coverage"]), false)
        );
        assert_eq!(
            checks(&["fmt", "coverage"]),
            with_coverage(checks(&["fmt"]), true)
        );
        assert_eq!(checks(&["fmt"]), with_coverage(checks(&["fmt"]), false));
    }

    #[test]
    fn each_coverage_report_file_is_one_llvm_cov_report() {
        let cli = Cli::try_parse_from([
            "cargo-crucible",
            "--coverage-cobertura",
            "out/cobertura.xml",
            "--coverage-html",
            "out/html",
            "--coverage-text",
            "out/coverage.txt",
            "--coverage-lcov",
            "out/lcov.info",
        ])
        .expect("cli");

        assert_eq!(
            vec![
                vec!["--cobertura", "--output-path", "out/cobertura.xml"],
                vec!["--html", "--output-dir", "out/html"],
                vec!["--text", "--output-path", "out/coverage.txt"],
                vec!["--lcov", "--output-path", "out/lcov.info"],
            ],
            coverage_reports(&cli)
        );

        let none = Cli::try_parse_from(["cargo-crucible"]).expect("cli");
        assert!(coverage_reports(&none).is_empty());
    }

    #[test]
    fn a_clover_report_asks_for_coverage() {
        for option in [
            "--coverage-clover",
            "--coverage-openclover",
            "--coverage-crap4j",
        ] {
            let cli = Cli::try_parse_from(["cargo-crucible", option, "out/clover.xml"])
                .unwrap_or_else(|error| panic!("{option}: {error}"));
            assert!(wants_coverage(&cli), "{option}");
        }
    }

    #[test]
    fn completion_prints_a_script_for_each_shell() {
        for shell in ["bash", "zsh", "fish"] {
            assert!(
                Cli::try_parse_from(["cargo-crucible", "--completion", shell]).is_ok(),
                "{shell}"
            );
        }
        assert!(Cli::try_parse_from(["cargo-crucible", "--completion", "tcsh"]).is_err());
        assert!(Cli::try_parse_from(["cargo-crucible", "--completion"]).is_err());
    }

    #[test]
    fn init_writes_a_starter_crucible_toml_once() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = directory.path();
        assert_eq!(0, run_init(root).expect("init"));
        let file = root.join(config::FILE);
        assert!(file.is_file());
        assert!(
            std::fs::read_to_string(&file)
                .expect("read")
                .contains("cacheDirectory")
        );
        assert_eq!(1, run_init(root).expect("second init"));
    }

    #[test]
    fn the_real_scripts_offer_every_long_option() {
        let mut command = Cli::command();
        command.build();
        let options = command
            .get_arguments()
            .filter_map(|arg| arg.get_long())
            .collect::<Vec<_>>();
        for expected in ["executor", "completion", "reproducible", "help", "version"] {
            assert!(options.contains(&expected), "{options:?}");
        }

        for shell in [
            completion::Shell::Bash,
            completion::Shell::Zsh,
            completion::Shell::Fish,
        ] {
            let script = completion::script(shell, &Cli::command());
            for option in &options {
                assert!(script.contains(option), "{shell:?} lacks --{option}");
            }
        }
    }

    #[test]
    fn help_documents_every_option_and_only_options_that_parse() {
        // HELP.md's options table against the parser, as PHP's
        // DocumentedOptionsTest holds its HELP.md to its parser (D-058).
        let help = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../HELP.md"))
            .expect("HELP.md");
        let table = help
            .split("\n## Options\n")
            .nth(1)
            .and_then(|rest| rest.split("\n## ").next())
            .expect("an options table");
        let documented = table
            .lines()
            .filter_map(|line| line.strip_prefix("| "))
            .filter_map(|row| row.split(" | ").next())
            .flat_map(|cell| cell.split('`').skip(1).step_by(2))
            .filter_map(|code| code.strip_prefix("--"))
            .map(|code| code.split([' ', '[', '=']).next().unwrap_or(code))
            .collect::<std::collections::BTreeSet<_>>();

        let mut command = Cli::command();
        command.build();
        let mut taken = std::collections::BTreeSet::new();
        let mut missing = Vec::new();
        for arg in command.get_arguments() {
            let Some(long) = arg.get_long() else { continue };
            if !documented.contains(long) {
                missing.push(long);
            }
            taken.insert(long);
            taken.extend(arg.get_visible_aliases().into_iter().flatten());
        }
        let unknown = documented
            .iter()
            .filter(|long| !taken.contains(*long))
            .collect::<Vec<_>>();

        assert!(missing.is_empty(), "HELP.md lacks --{missing:?}");
        assert!(
            unknown.is_empty(),
            "HELP.md documents --{unknown:?}, which do not parse"
        );
    }

    #[test]
    fn reproducible_is_an_option() {
        assert!(Cli::try_parse_from(["cargo-crucible", "--reproducible"]).is_ok());
        assert!(
            Cli::try_parse_from([
                "cargo-crucible",
                "--reproducible",
                "--coverage-crap4j",
                "out/crap4j.xml"
            ])
            .is_ok()
        );
    }

    #[test]
    fn the_exit_policy_options_describe_a_test_run() {
        for option in [
            "--fail-on-empty-test-suite",
            "--no-fail-on-empty-test-suite",
            "--stop-on-failure",
            "--fail-on-flaky",
            "--fail-on-skipped",
            "--fail-on-all-issues",
        ] {
            assert!(
                Cli::try_parse_from(["cargo-crucible", option]).is_ok(),
                "{option}"
            );

            for mode in ["--list", "--doctor", "--no-tests", "--rules"] {
                assert!(
                    Cli::try_parse_from(["cargo-crucible", option, mode]).is_err(),
                    "{option} {mode}"
                );
            }
        }
    }

    #[test]
    fn exclude_filter_repeats_and_is_test_only() {
        let cli = Cli::try_parse_from([
            "cargo-crucible",
            "--exclude-filter",
            "slow",
            "--exclude-filter",
            "flaky",
        ])
        .expect("exclusions");
        assert_eq!(
            vec!["slow".to_string(), "flaky".to_string()],
            cli.exclude_filter
        );

        for mode in ["--list", "--doctor", "--no-tests", "--rules"] {
            assert!(
                Cli::try_parse_from(["cargo-crucible", "--exclude-filter", "x", mode]).is_err(),
                "{mode}"
            );
        }
    }

    #[test]
    fn rules_and_explain_are_modes_of_their_own() {
        assert!(Cli::try_parse_from(["cargo-crucible", "--rules"]).is_ok());
        assert!(Cli::try_parse_from(["cargo-crucible", "--explain", "view-missing"]).is_ok());
        assert!(Cli::try_parse_from(["cargo-crucible", "--rules", "--explain", "x"]).is_err());
        assert!(Cli::try_parse_from(["cargo-crucible", "--rules", "--list"]).is_err());
        assert!(Cli::try_parse_from(["cargo-crucible", "--rules", "--check", "laravel"]).is_err());
        assert!(Cli::try_parse_from(["cargo-crucible", "--explain", "x", "--doctor"]).is_err());
    }

    #[test]
    fn a_configured_check_runs_in_its_working_dir() {
        let directory = pkgid_workspace("app");
        let steps = configured_steps(directory.path());

        assert_eq!(1, steps.len());
        assert_eq!("pkgid", steps[0].name);
        assert_eq!(
            report::Outcome::Passed,
            steps[0].outcome,
            "{:?}",
            steps[0].detail
        );
    }

    #[test]
    fn a_working_dir_outside_the_root_or_missing_is_a_config_error() {
        for working_dir in ["..", "missing", "/"] {
            let directory = pkgid_workspace(working_dir);
            let steps = configured_steps(directory.path());

            assert_eq!(1, steps.len(), "{working_dir}");
            assert_eq!("config", steps[0].name, "{working_dir}");
            assert_eq!(report::Outcome::Error, steps[0].outcome, "{working_dir}");
        }
    }

    #[test]
    fn an_unreadable_configuration_refuses_the_run_before_its_tests() {
        // Before D-059 the tests ran first and the `config` error came after.
        let directory = pkgid_workspace("missing");
        let cli = Cli::try_parse_from(["cargo-crucible"]).expect("cli");

        let config = Config::load(directory.path(), None, false).expect("config");
        let report =
            run_report(&cli, directory.path(), &config, &Progress::disabled()).expect("report");

        assert_eq!(
            vec!["config"],
            report
                .steps
                .iter()
                .map(|step| step.name.as_str())
                .collect::<Vec<_>>()
        );
        assert_eq!(2, report.exit_code());
    }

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
    fn watch_is_a_mode_of_its_own() {
        let watch = Cli::try_parse_from(["cargo-crucible", "--watch"]).expect("watch");
        assert!(watch.watch);
        assert!(Cli::try_parse_from(["cargo-crucible", "--watch", "--list"]).is_err());
        assert!(Cli::try_parse_from(["cargo-crucible", "--watch", "--doctor"]).is_err());
    }

    #[test]
    fn no_tests_is_a_check_only_mode() {
        let cli = Cli::try_parse_from(["cargo-crucible", "--no-tests", "--check", "laravel"])
            .expect("no tests");
        assert!(cli.no_tests);

        assert!(Cli::try_parse_from(["cargo-crucible", "--no-tests", "--list"]).is_err());
        assert!(Cli::try_parse_from(["cargo-crucible", "--no-tests", "--retries", "2"]).is_err());
        assert!(Cli::try_parse_from(["cargo-crucible", "--no-tests", "--filter", "x"]).is_err());
        assert!(
            Cli::try_parse_from(["cargo-crucible", "--no-tests", "--executor", "cargo"]).is_err()
        );
        assert!(Cli::try_parse_from(["cargo-crucible", "--no-tests", "--doctor"]).is_err());
        assert!(Cli::try_parse_from(["cargo-crucible", "--no-tests", "--watch"]).is_ok());
    }

    #[test]
    fn config_and_no_config_are_opposites() {
        let cli = Cli::try_parse_from(["cargo-crucible", "--config", "ci.toml"]).expect("config");
        assert_eq!(Some(PathBuf::from("ci.toml")), cli.config);
        assert!(!cli.no_config);

        let cli = Cli::try_parse_from(["cargo-crucible", "--no-config"]).expect("no config");
        assert!(cli.no_config);

        assert!(
            Cli::try_parse_from(["cargo-crucible", "--no-config", "--config", "ci.toml"]).is_err()
        );
    }

    #[test]
    fn report_targets_parse() {
        let cli = Cli::try_parse_from([
            "cargo-crucible",
            "--report",
            "junit=target/junit.xml",
            "--report",
            "sarif=out.sarif",
        ])
        .expect("reports");

        assert_eq!(2, cli.reports.len());
        assert_eq!(Some(Format::Junit), cli.reports[0].format);
        assert_eq!(PathBuf::from("target/junit.xml"), cli.reports[0].path);
        assert_eq!(Some(Format::Sarif), cli.reports[1].format);

        // Another name may be a report-format plugin's, resolved once they are read (D-050).
        let plugin =
            Cli::try_parse_from(["cargo-crucible", "--report", "html=x.html"]).expect("plugin");
        assert_eq!(None, plugin.reports[0].format);
        assert_eq!("html", plugin.reports[0].name);
        assert!(report_plugins(&plugin.reports, &Default::default()).is_err());

        assert!(Cli::try_parse_from(["cargo-crucible", "--report", "junit"]).is_err());
        assert!(Cli::try_parse_from(["cargo-crucible", "--report", "=x"]).is_err());
        assert!(Cli::try_parse_from(["cargo-crucible", "--report", "junit="]).is_err());
        assert!(Cli::try_parse_from(["cargo-crucible", "--report", "junit=x", "--list"]).is_err());
    }

    #[test]
    fn extensions_list_checks_runners_and_plugins_a_plugin_replacing_its_namesake() {
        let plugin = |name: &str, kind, program: &str| {
            (
                name.to_string(),
                plugins::Plugin {
                    name: name.to_string(),
                    kind,
                    argv: vec![program.to_string()],
                    description: Some(format!("{name} by a plugin")),
                },
            )
        };
        let configured = std::collections::BTreeMap::from([
            plugin("junit", plugins::Kind::ReportFormat, "junit-writer"),
            plugin("tap", plugins::Kind::Subscriber, "tap-writer"),
            plugin("dots", plugins::Kind::ProgressView, "./dots.sh"),
        ]);
        let checks = vec![checks::ExternalCheck {
            name: "typos".to_string(),
            argv: vec!["typos".to_string()],
            format: CheckFormat::Exit,
            changed: false,
            timeout: None,
            working_dir: Some(PathBuf::from("docs")),
        }];
        let runners = std::collections::BTreeMap::from([("js".to_string(), "node".to_string())]);
        let root = Path::new("/w");
        let found = |program: &str, directory: &Path| {
            program == "node"
                || program == "junit-writer"
                || (program == "typos" && directory == root.join("docs"))
        };

        let entries = extension_entries(&configured, &checks, &runners, root, &found);
        let row = |key: &str| {
            entries
                .iter()
                .find(|entry| entry.key == key)
                .unwrap_or_else(|| panic!("{key} listed"))
        };

        let kinds: Vec<&str> = entries.iter().map(|entry| entry.kind).collect();
        assert_eq!(8 + 1 + 6 + 1 + 1 + 1, entries.len(), "{kinds:?}");
        assert_eq!(
            1,
            entries.iter().filter(|entry| entry.key == "junit").count()
        );
        assert_eq!(Some("junit-writer".to_string()), row("junit").program);
        assert_eq!("junit by a plugin", row("junit").description);
        assert!(row("junit").available);
        assert_eq!(None, row("sarif").program);
        assert!(row("sarif").available);
        assert_eq!("subscriber", row("tap").kind);
        assert!(!row("tap").available);
        assert_eq!("progress-view", row("dots").kind);
        assert!(!row("dots").available);
        assert_eq!("check", row("typos").kind);
        assert!(
            row("typos").available,
            "found in the check's working directory"
        );
        assert_eq!("runner", row("js").kind);
        assert!(row("js").available);
        assert_eq!(Some("report-format"), kinds.first().copied());
    }

    #[test]
    fn extra_reports_are_written_and_parents_created() {
        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("nested/junit.xml");
        let mut report = crate::report::Report::new("cargo crucible", crate::report::TOOL);
        report
            .steps
            .push(crate::report::Step::passed("tests", Some(0), 1));

        write_reports(
            &report,
            &[ReportTarget {
                name: "junit".to_string(),
                format: Some(Format::Junit),
                path: path.clone(),
            }],
        )
        .expect("write");

        let written = std::fs::read_to_string(&path).expect("read");
        assert!(written.contains("<testsuite"));
    }

    #[test]
    fn doctor_is_a_mode_of_its_own() {
        let doctor = Cli::try_parse_from(["cargo-crucible", "--doctor"]).expect("doctor");
        assert!(doctor.doctor);
        assert!(Cli::try_parse_from(["cargo-crucible", "--doctor", "--check", "cpd"]).is_err());
        assert!(Cli::try_parse_from(["cargo-crucible", "--doctor", "--changed"]).is_err());
    }

    #[test]
    fn shard_accepts_a_valid_slice_and_rejects_the_rest() {
        assert_eq!(Ok((1, 4)), parse_shard("1/4"));
        assert_eq!(Ok((4, 4)), parse_shard("4/4"));
        assert!(parse_shard("0/4").is_err());
        assert!(parse_shard("5/4").is_err());
        assert!(parse_shard("1/0").is_err());
        assert!(parse_shard("one/four").is_err());
    }

    #[test]
    fn executor_and_retry_options_parse() {
        let cli = Cli::try_parse_from([
            "cargo-crucible",
            "--executor",
            "nextest",
            "--retries",
            "2",
            "--shard",
            "1/4",
        ])
        .expect("executor options");

        assert_eq!(ExecutorChoice::Nextest, cli.executor);
        assert_eq!(Some(2), cli.retries);
        assert_eq!(Some((1, 4)), cli.shard);
    }

    #[test]
    fn test_threads_and_jobs_are_positive_and_test_only() {
        let cli = Cli::try_parse_from(["cargo-crucible", "--test-threads", "1", "--jobs", "4"])
            .expect("test options");

        assert_eq!(Some(1), cli.test_threads);
        assert_eq!(Some(4), cli.jobs);

        assert!(Cli::try_parse_from(["cargo-crucible", "--test-threads", "0"]).is_err());
        assert!(Cli::try_parse_from(["cargo-crucible", "--jobs", "0"]).is_err());
        assert!(Cli::try_parse_from(["cargo-crucible", "--test-threads", "1", "--list"]).is_err());
        assert!(
            Cli::try_parse_from([
                "cargo-crucible",
                "--jobs",
                "4",
                "--no-tests",
                "--check",
                "fmt"
            ])
            .is_err()
        );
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
