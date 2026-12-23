//! The run's history and orders on the PHP side: each run records its tests
//! in `.crucible.cache/results.json`, PHP Crucible's result cache, and
//! `--order-by` runs the files in the lib's orders over it.

mod common;
use common::{crucible, said, says};

const PASSING: &str =
    "# A\n\n```php\nit('holds', function (): void { expect(1)->toBe(1); });\n```\n";
const FAILING: &str =
    "# B\n\n```php\nit('breaks', function (): void { expect(1)->toBe(2); });\n```\n";

fn project(test: &str) -> std::path::PathBuf {
    let root = common::root("order", test, &["tests"]);
    // The passing file is the larger, so it runs first by default.
    std::fs::write(
        root.join("tests/A.crucible.md"),
        format!("{PASSING}\n<!-- padding -->\n"),
    )
    .unwrap();
    std::fs::write(root.join("tests/B.crucible.md"), FAILING).unwrap();
    root
}

/// The files in the order their suites started, from the event stream.
fn started(root: &std::path::Path, args: &[&str]) -> (Vec<String>, String) {
    let events = root.join("events.jsonl");
    let mut line = vec!["--jobs", "1", "--events", events.to_str().unwrap()];
    line.extend_from_slice(args);
    let output = crucible(root, &line);
    let stream = std::fs::read_to_string(&events).unwrap();
    let files = stream
        .lines()
        .filter(|line| line.contains("\"event\":\"suite:start\""))
        .map(|line| {
            let event: serde_json::Value = serde_json::from_str(line).unwrap();
            event["file"].as_str().unwrap().to_owned()
        })
        .collect();
    (files, said(&output))
}

#[test]
fn a_run_keeps_php_crucibles_result_cache() {
    let root = project("cache");
    let (_, said) = started(&root, &[]);
    let cache: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(root.join(".crucible.cache/results.json")).unwrap(),
    )
    .unwrap();
    std::fs::remove_dir_all(&root).unwrap();

    assert_eq!(1, cache["version"], "{said}");
    let tests = &cache["tests"];
    assert_eq!(
        "pass",
        tests["tests/A.crucible.md::it holds"]["outcomes"][0]
    );
    assert_eq!(
        "fail",
        tests["tests/B.crucible.md::it breaks"]["outcomes"][0]
    );
    assert!(tests["tests/A.crucible.md::it holds"]["duration"].is_number());
}

#[test]
fn defects_run_the_file_that_failed_last_first() {
    let root = project("defects");
    let (default, _) = started(&root, &[]);
    let (reverse, _) = started(&root, &["--order-by", "reverse"]);
    let (defects, said) = started(&root, &["--order-by", "defects"]);
    std::fs::remove_dir_all(&root).unwrap();

    assert_eq!(vec!["tests/A.crucible.md", "tests/B.crucible.md"], default);
    assert_eq!(vec!["tests/B.crucible.md", "tests/A.crucible.md"], reverse);
    assert_eq!(vec!["tests/B.crucible.md", "tests/A.crucible.md"], defects);
    says(&said, &["crucible: the files run in the order defects\n"]);
}

#[test]
fn random_says_its_seed_and_replays_it() {
    let root = project("random");
    let (first, said) = started(
        &root,
        &["--order-by", "random", "--random-order-seed", "42"],
    );
    let (again, _) = started(
        &root,
        &["--order-by", "random", "--random-order-seed", "42"],
    );
    std::fs::remove_dir_all(&root).unwrap();

    says(
        &said,
        &["crucible: the files run in the order random, seed 42\n"],
    );
    assert_eq!(first, again);
}

#[test]
fn php_retries_recover_a_test_and_record_flakiness() {
    let root = common::root("order", "retry", &["tests"]);
    std::fs::write(
        root.join("tests/retry.crucible.md"),
        "# Retry\n\n```php\n$GLOBALS['retryAttempt'] = 0;\nit('flaky', function (): void {\n    $GLOBALS['retryAttempt']++;\n    expect($GLOBALS['retryAttempt'])->toBe(2);\n});\n```\n",
    )
    .unwrap();
    let events = root.join("events.jsonl");
    let output = crucible(
        &root,
        &[
            "--events",
            events.to_str().unwrap(),
            "--retries",
            "1",
            "--fail-on-flaky",
        ],
    );
    let said = said(&output);
    let stream = std::fs::read_to_string(&events).unwrap();
    let history: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(root.join(".crucible.cache/results.json")).unwrap(),
    )
    .unwrap();
    std::fs::remove_dir_all(&root).unwrap();

    assert_eq!(Some(1), output.status.code(), "{said}");
    assert!(said.contains("tests passed after a retry"), "{said}");
    let finish: serde_json::Value = stream
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .find(|event: &serde_json::Value| event["event"] == "test:finish")
        .expect("test finish");
    assert_eq!("pass", finish["outcome"]);
    assert_eq!(true, finish["flaky"]);
    assert_eq!(
        1,
        history["tests"]["tests/retry.crucible.md::it flaky"]["flaky"]
    );
}

#[test]
fn a_fixed_test_is_not_flaky_without_a_retry() {
    let root = common::root("order", "fixed", &["tests"]);
    let file = root.join("tests/fixed.crucible.md");
    std::fs::write(&file, FAILING).unwrap();
    assert_eq!(Some(1), crucible(&root, &[]).status.code());
    std::fs::write(
        &file,
        "# B\n\n```php\nit('breaks', function (): void { expect(1)->toBe(1); });\n```\n",
    )
    .unwrap();
    let output = crucible(&root, &["--last-failed", "--fail-on-flaky"]);
    let said = said(&output);
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(Some(0), output.status.code(), "{said}");
}

#[test]
fn php_retry_coverage_keeps_lines_from_each_attempt() {
    let root = common::root("order", "retry-coverage", &["tests", "app"]);
    common::write_config(&root, &serde_json::json!({"php": {"source": ["app"]}}));
    std::fs::write(
        root.join("app/branch.php"),
        "<?php\nfunction branch(int $n): int {\n    if ($n === 1) {\n        return 1;\n    }\n    return 2;\n}\n",
    )
    .unwrap();
    std::fs::write(
        root.join("tests/retry.crucible.md"),
        "# Retry\n\n```php\nrequire_once getcwd() . '/app/branch.php';\n$GLOBALS['coverageAttempt'] = 0;\nit('branches', function (): void {\n    $GLOBALS['coverageAttempt']++;\n    expect(branch($GLOBALS['coverageAttempt']))->toBe(2);\n});\n```\n",
    )
    .unwrap();
    let output = crucible(&root, &["--coverage", "--retries", "1"]);
    let said = said(&output);
    let lines: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(root.join(".crucible.cache/coverage-lines.json")).unwrap(),
    )
    .unwrap();
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(Some(0), output.status.code(), "{said}");
    let covered = lines["tests"]["tests/retry.crucible.md::it branches"]["app/branch.php"]
        .as_array()
        .unwrap();
    assert!(covered.contains(&serde_json::json!(4)), "{covered:?}");
    assert!(covered.contains(&serde_json::json!(6)), "{covered:?}");
}

#[test]
fn php_repeat_runs_each_test_once_per_requested_iteration() {
    let root = common::root("order", "repeat", &["tests"]);
    std::fs::write(
        root.join("tests/repeat.crucible.md"),
        "# Repeat\n\n```php\n$GLOBALS['repeatCount'] = 0;\nit('repeats', function (): void {\n    $GLOBALS['repeatCount']++;\n    expect(true)->toBe(true);\n});\n```\n",
    )
    .unwrap();
    let events = root.join("events.jsonl");
    let output = crucible(
        &root,
        &["--events", events.to_str().unwrap(), "--repeat", "2"],
    );
    let said = said(&output);
    let stream = std::fs::read_to_string(&events).unwrap();
    std::fs::remove_dir_all(&root).unwrap();

    assert_eq!(Some(0), output.status.code(), "{said}");
    let finishes: Vec<serde_json::Value> = stream
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .filter(|event: &serde_json::Value| event["event"] == "test:finish")
        .collect();
    assert_eq!(1, finishes.len());
    assert_eq!("pass", finishes[0]["outcome"]);
    assert_eq!(2, finishes[0]["assertions"]);
}

#[test]
fn php_stop_on_failure_does_not_run_later_tests_in_the_file() {
    let root = common::root("order", "stop", &["tests"]);
    std::fs::write(
        root.join("tests/stop.crucible.md"),
        "# Stop\n\n```php\nit('fails', function (): void { expect(1)->toBe(2); });\nit('later', function (): void { expect(true)->toBe(true); });\n```\n",
    )
    .unwrap();
    let events = root.join("events.jsonl");
    let output = crucible(
        &root,
        &["--events", events.to_str().unwrap(), "--stop-on-failure"],
    );
    let said = said(&output);
    let stream = std::fs::read_to_string(&events).unwrap();
    std::fs::remove_dir_all(&root).unwrap();

    assert_eq!(Some(1), output.status.code(), "{said}");
    let finishes: Vec<serde_json::Value> = stream
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .filter(|event: &serde_json::Value| event["event"] == "test:finish")
        .collect();
    assert_eq!(1, finishes.len());
    assert!(finishes[0]["id"].as_str().unwrap().ends_with("it fails"));
}

#[test]
fn an_order_that_cannot_run_is_refused() {
    let root = project("refused");
    for (args, why) in [
        (&["--order-by", "size"][..], "PHP tests declare none"),
        (
            &["--random-order-seed", "3"][..],
            "--random-order-seed needs --order-by random",
        ),
        (
            &["--order-by", "fastest"][..],
            "no order \"fastest\": the orders are",
        ),
    ] {
        let output = crucible(&root, args);
        let said = said(&output);
        says(&said, &[why]);
        assert_eq!(Some(2), output.status.code(), "{said}");
    }
    std::fs::remove_dir_all(&root).unwrap();
}
