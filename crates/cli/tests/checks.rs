//! The checks the root `crucible.toml` declares: run before the tests, each
//! judged by its tool's one requirement, a failed one failing the run.
//! PHPStan and phpcpd-next are the real packages, linked from the project
//! `CRUCIBLE_ORACLE` names; without it those tests are ignored by name.
//!
//! Unix only: they run `sh`, `true` or shell scripts, and link the oracle with a symlink.
#![cfg(unix)]

use std::path::PathBuf;

mod common;
use common::{crucible, said, says};

const PASSING: &str =
    "# A\n\n```php\nit('holds', function (): void { expect(1)->toBe(1); });\n```\n";

fn project(test: &str, checks: &str) -> PathBuf {
    let root = common::root("checks", test, &["tests"]);
    std::fs::write(root.join("tests/A.crucible.md"), PASSING).unwrap();
    let value: serde_json::Value =
        serde_json::from_str(&format!("{{\"checks\": {checks}}}")).unwrap();
    common::write_config(&root, &value);
    root
}

/// Runs Crucible with `--events`, reads the stream and removes the project.
fn run_events(root: &std::path::Path) -> (std::process::Output, String) {
    let events = root.join("events.jsonl");
    let output = crucible(root, &["--events", events.to_str().unwrap()]);
    let stream = std::fs::read_to_string(&events).unwrap();
    std::fs::remove_dir_all(root).unwrap();
    (output, stream)
}

#[test]
fn a_command_passes_on_exit_zero_and_fails_with_what_it_printed() {
    let root = project(
        "commands",
        r#"{"quiet": {"command": ["true"]}, "loud": {"command": ["sh", "-c", "echo it broke; exit 3"]}}"#,
    );
    let (output, stream) = run_events(&root);
    let said = said(&output);

    says(
        &said,
        &[
            "crucible: 2 checks",
            "FAIL  check loud, ",
            "      exit 3\n      it broke\n",
            "check quiet: pass, ",
        ],
    );
    // The checks are said before the tests, and the tests still run.
    assert!(
        said.find("check quiet").unwrap() < said.find("1 tests in 1 files").unwrap(),
        "{said}"
    );
    assert!(said.contains(": 1 pass"), "{said}");
    assert!(said.contains("1 of 2 checks did not pass"), "{said}");
    assert_eq!(Some(1), output.status.code(), "{said}");

    // Their events lead the stream, after run:start.
    let names: Vec<&str> = stream
        .lines()
        .map(|line| {
            line.split("\"event\":\"")
                .nth(1)
                .unwrap()
                .split('"')
                .next()
                .unwrap()
        })
        .collect();
    assert_eq!(
        ["run:start", "check:finish", "check:finish"],
        names[..3],
        "{stream}"
    );
    assert!(
        stream.contains(r#""name":"loud","outcome":"fail""#),
        "{stream}"
    );
}

#[test]
fn a_command_past_its_timeout_is_killed_and_errors() {
    let root = project(
        "timeout",
        r#"{"slow": {"command": ["sleep", "5"], "timeout": 0.2}}"#,
    );
    let output = crucible(&root, &[]);
    std::fs::remove_dir_all(&root).unwrap();
    let said = said(&output);

    assert!(said.contains("ERROR check slow, 0.2"), "{said}");
    assert!(said.contains("killed after 0.2 s, its timeout"), "{said}");
    assert_eq!(Some(1), output.status.code(), "{said}");
}

#[test]
fn a_check_that_names_no_tool_or_two_or_a_setting_its_tool_lacks_refuses_the_run() {
    for (checks, why) in [
        (
            r#"{"x": {}}"#,
            "the check `x` with 0 tools; a check names one: command, phpstan or phpcpd",
        ),
        (
            r#"{"x": {"command": ["true"], "phpstan": "p.neon"}}"#,
            "the check `x` with 2 tools",
        ),
        (
            r#"{"x": {"command": []}}"#,
            "the check `x` with a command that is no list of its words",
        ),
        (
            r#"{"x": {"command": ["true"], "preset": "laravel"}}"#,
            "the check `x` with `preset`, which its tool does not take",
        ),
        (
            r#"{"x": {"phpcpd": ["app"]}}"#,
            "the check `x` without `clones`",
        ),
        (
            r#"{"x": {"command": ["true"], "timeout": 0}}"#,
            "a timeout that is no number of seconds above 0",
        ),
    ] {
        let root = project("refused", checks);
        let output = crucible(&root, &[]);
        std::fs::remove_dir_all(&root).unwrap();
        let said = said(&output);
        assert!(said.contains(why), "{checks}: {said}");
        assert_eq!(Some(2), output.status.code(), "{checks}: {said}");
    }
}

const TWICE: &str = r#"<?php

declare(strict_types=1);

final class NAME
{
    /** @param list<int> $values */
    public function spread(array $values): int
    {
        $total = 0;
        $count = 0;
        foreach ($values as $value) {
            if ($value > 10) {
                $total += $value * 2;
                $count += 1;
            } elseif ($value > 5) {
                $total += $value * 3;
                $count += 2;
            } else {
                $total += $value * 4;
                $count += 3;
            }
        }

        return $count === 0 ? 0 : intdiv($total, $count);
    }
}
"#;

/// A project with the oracle's `vendor` linked in and two classes that are
/// one clone, `app/Wrong.php` passing a string where PHPStan wants an int.
fn oracle(test: &str, checks: &str) -> PathBuf {
    let oracle = PathBuf::from(
        std::env::var("CRUCIBLE_ORACLE").expect("CRUCIBLE_ORACLE names the oracle project"),
    );
    let root = project(test, checks);
    std::os::unix::fs::symlink(oracle.join("vendor"), root.join("vendor")).unwrap();
    std::fs::create_dir_all(root.join("app")).unwrap();
    std::fs::write(root.join("app/One.php"), TWICE.replace("NAME", "One")).unwrap();
    std::fs::write(root.join("app/Two.php"), TWICE.replace("NAME", "Two")).unwrap();
    std::fs::write(root.join("app/Wrong.php"), "<?php\n\ndeclare(strict_types=1);\n\nfunction wrong(): int\n{\n    return intdiv('9', 2);\n}\n").unwrap();
    std::fs::write(
        root.join("phpstan.neon"),
        "parameters:\n    level: max\n    paths:\n        - app\n    crucibleCoverage:\n        path: null\n    crucibleObservedTypes:\n        path: null\n",
    )
    .unwrap();
    root
}

#[test]
#[ignore = "needs CRUCIBLE_ORACLE: a project with phpstan/phpstan and phpcpd-next/phpcpd installed"]
fn phpstan_fails_on_each_finding_and_phpcpd_on_a_count_other_than_the_one_declared() {
    let root = oracle(
        "oracle",
        r#"{"stan": {"phpstan": "phpstan.neon"}, "held": {"phpcpd": ["app"], "clones": 1, "minTokens": 40}, "fell": {"phpcpd": ["app"], "clones": 2, "minTokens": 40}}"#,
    );
    let mut config: serde_json::Value =
        toml::from_str(&std::fs::read_to_string(root.join("crucible.toml")).unwrap()).unwrap();
    config["php"]["bootstrap"] = serde_json::json!("vendor/autoload.php");
    common::write_config(&root, &config);
    let output = crucible(&root, &[]);
    std::fs::remove_dir_all(&root).unwrap();
    let said = said(&output);

    says(
        &said,
        &[
            "FAIL  check stan, ",
            "      expected 0, found 1\n      app/Wrong.php:7  ",
            "[argument.type]",
            "check held: pass, ",
        ],
    );
    // One clone fewer than declared fails too: the number is lowered with it.
    assert!(said.contains("FAIL  check fell, "), "{said}");
    assert!(said.contains("      expected 2, found 1\n      25 lines duplicated across app/One.php:3 ↔ app/Two.php:3\n"), "{said}");
    assert_eq!(Some(1), output.status.code(), "{said}");
}

#[test]
fn a_gating_check_stops_before_the_tests() {
    let root = project(
        "gate",
        r#"{"types": {"command": ["sh", "-c", "echo it broke; exit 3"], "gate": true}}"#,
    );
    // The test would report pass if it ran; the gate stops before it starts.
    let (output, stream) = run_events(&root);
    let said = said(&output);
    says(
        &said,
        &[
            "FAIL  check types, ",
            "crucible: tests not run: gate check types did not pass",
        ],
    );
    assert!(!said.contains("tests in 1 files"), "{said}");
    assert!(!said.contains(" 1 pass"), "{said}");
    assert_eq!(Some(1), output.status.code(), "{said}");
    assert!(stream.contains(r#""event":"run:start""#), "{stream}");
    assert!(stream.contains(r#""event":"check:finish""#), "{stream}");
    assert!(stream.contains(r#""event":"run:finish""#), "{stream}");
    assert!(!stream.contains("suite:start"), "{stream}");
    assert!(!stream.contains("test:start"), "{stream}");
}

#[test]
fn a_phpstan_check_passes_its_memory_limit_to_phpstan() {
    let root = project(
        "phpstan-memory",
        r#"{"stan": {"phpstan": "phpstan.neon", "memoryLimit": "1G"}}"#,
    );
    std::fs::write(root.join("phpstan.neon"), "parameters:\n    level: max\n").unwrap();
    std::fs::create_dir_all(root.join("vendor/bin")).unwrap();
    std::fs::write(
        root.join("vendor/bin/phpstan"),
        r#"<?php
file_put_contents(__DIR__.'/../../args.txt', implode(' ', array_slice($argv, 1))."\n");
echo json_encode(['totals' => ['errors' => 0, 'file_errors' => 0], 'files' => new stdClass(), 'errors' => []]);
"#,
    )
    .unwrap();
    let output = crucible(&root, &[]);
    let said = said(&output);
    let args = std::fs::read_to_string(root.join("args.txt")).unwrap_or_default();
    std::fs::remove_dir_all(&root).unwrap();

    assert!(said.contains("check stan: pass"), "{said}");
    assert!(args.contains("--memory-limit=1G"), "{args}");
    assert_eq!(Some(0), output.status.code(), "{said}");
}

#[test]
fn phpstan_is_a_gate_by_default_and_no_gate_lets_the_tests_run() {
    let root = project("gate-default", r#"{"types": {"phpstan": "phpstan.neon"}}"#);
    let output = crucible(&root, &[]);
    let first = said(&output);
    assert!(first.contains("ERROR check types, "), "{first}");
    assert!(
        first.contains("crucible: tests not run: gate check types did not pass"),
        "{first}"
    );
    assert_eq!(Some(1), output.status.code(), "{first}");

    let output = crucible(&root, &["--no-gate"]);
    let second = said(&output);
    std::fs::remove_dir_all(&root).unwrap();
    assert!(second.contains("1 tests in 1 files"), "{second}");
    assert_eq!(Some(1), output.status.code(), "{second}");
}

#[test]
fn rust_side_tables_and_checks_in_the_general_config_are_ignored_by_php() {
    let root = project(
        "shared-config",
        r#"{"quiet": {"command": ["true"]}, "cargo": {"argv": ["true"]}}"#,
    );
    let mut config: serde_json::Value =
        toml::from_str(&std::fs::read_to_string(root.join("crucible.toml")).unwrap()).unwrap();
    config["rust"] = serde_json::json!({
        "laravel": {"ignore": ["view-missing"]},
        "runners": {"js": {"argv": ["node"], "format": "junit"}}
    });
    common::write_config(&root, &config);
    let (output, _stream) = run_events(&root);
    let said = said(&output);

    says(
        &said,
        &[
            "crucible: 1 checks",
            "check quiet: pass",
            "1 tests in 1 files",
        ],
    );
    assert_eq!(Some(0), output.status.code(), "{said}");
}
