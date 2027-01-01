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
    assert!(Cli::try_parse_from(["cargo-crucible", "--no-tests", "--executor", "cargo"]).is_err());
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

    assert!(Cli::try_parse_from(["cargo-crucible", "--no-config", "--config", "ci.toml"]).is_err());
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
        directory.path(),
        &std::collections::BTreeMap::new(),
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
        Cli::try_parse_from(["cargo-crucible", "--changed", "--related", "src/lib.rs"]).is_err()
    );
}
