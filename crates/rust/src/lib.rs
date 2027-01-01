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
mod flow;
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
mod runner_flow;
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
use flow::*;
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
use runner_flow::*;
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
        let doctor_plugins = if cli.reports.is_empty() {
            std::collections::BTreeMap::new()
        } else {
            plugins::load(&root).unwrap_or_default()
        };
        emit(&report, format, &cli.reports, &root, &doctor_plugins)?;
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
            emit(&report, format, &cli.reports, &root, &plugins)?;
            std::process::exit(report.exit_code());
        }

        return watch_loop(&cli, &root, &config, format, &plugins);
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
        write_reports(&report, &cli.reports, &root, &plugins)?;
    } else {
        emit(&report, format, &cli.reports, &root, &plugins)?;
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

fn emit(
    report: &Report,
    format: Format,
    reports: &[ReportTarget],
    root: &Path,
    plugins: &std::collections::BTreeMap<String, plugins::Plugin>,
) -> Result<()> {
    print!("{}", report.render(format));
    write_reports(report, reports, root, plugins)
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
    let result = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .and_then(|mut file| std::io::Write::write_all(&mut file, init::starter().as_bytes()));
    match result {
        Ok(()) => {
            println!("Created {}.", path.display());
            Ok(0)
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            println!("A crucible.toml already exists in {}.", root.display());
            Ok(1)
        }
        Err(error) => Err(error).with_context(|| format!("could not write {}", path.display())),
    }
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

fn write_reports(
    report: &Report,
    reports: &[ReportTarget],
    root: &Path,
    plugins: &std::collections::BTreeMap<String, plugins::Plugin>,
) -> Result<()> {
    report_plugins(reports, plugins)?;

    for target in reports {
        if let Some(plugin) = plugins::named(plugins, plugins::Kind::ReportFormat, &target.name) {
            plugins::report(plugin, root, &report.render(Format::Json), &target.path)?;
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
        let ignored: std::collections::BTreeSet<&str> =
            ignored.iter().map(String::as_str).collect();
        for name in listed(root, "cargo", &list)? {
            let (file, line) = place(directory, &name).unzip();
            tests.push(catalog::Test {
                executable: None,
                package: package.clone(),
                target: catalog::Target::Doc,
                marks: catalog::Marks {
                    ignored: ignored.contains(name.as_str()).then(String::new),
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
    if tests.is_empty() {
        history.save(config.cache_directory())?;
        return Ok(OrderedRun {
            output,
            flaky,
            spent,
        });
    }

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
    let packages: std::collections::HashMap<&str, &serde_json::Value> = metadata["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|package| Some((package["name"].as_str()?, package)))
        .collect();
    let no_package = serde_json::Value::Null;
    let inherited = std::env::var_os(if cfg!(target_os = "macos") {
        "DYLD_FALLBACK_LIBRARY_PATH"
    } else if cfg!(windows) {
        "PATH"
    } else {
        "LD_LIBRARY_PATH"
    });
    let mut environments: std::collections::HashMap<String, (PathBuf, Vec<(String, String)>)> =
        std::collections::HashMap::new();

    'tests: for test in &tests {
        let Some(executable) = &test.executable else {
            continue;
        };
        let id = test.id();
        let (directory, env) = environments.entry(test.package.clone()).or_insert_with(|| {
            let package = packages
                .get(test.package.as_str())
                .copied()
                .unwrap_or(&no_package);
            let directory = package["manifest_path"]
                .as_str()
                .and_then(|manifest| Path::new(manifest).parent())
                .unwrap_or(root)
                .to_path_buf();
            let env = ordered::cargo_env(
                package,
                &target_directory,
                &sysroot,
                &host,
                inherited.clone(),
            );
            (directory, env)
        });
        let args = ["--exact", &test.name].map(str::to_string);

        for _ in 0..cli.repeat.unwrap_or(1) {
            let mut attempt = 0;
            let mut attempts = 0.0;
            let (ran, outcome, seconds) = loop {
                let started = Instant::now();
                let ran = command::run_with_env(
                    directory,
                    &executable.display().to_string(),
                    &args,
                    env,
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
                spent.push((id.clone(), attempts));
            }
            if passed_on_retry {
                flaky.push(id.clone());
            }
            history.record(&id, outcome, Some(seconds), passed_on_retry);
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

fn watch_loop(
    cli: &Cli,
    root: &Path,
    config: &Config,
    format: Format,
    plugins: &std::collections::BTreeMap<String, plugins::Plugin>,
) -> Result<()> {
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
                if let Err(error) = write_reports(&report, &cli.reports, root, plugins) {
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
mod tests;
