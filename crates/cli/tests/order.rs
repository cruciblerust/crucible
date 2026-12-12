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
