//! Selecting by name and by change, and coverage, on projects of the test's
//! own whose autoloader is the real one: `composer dump-autoload` writes it.
//! A change runs the test files that reach it through class names or through
//! what a coverage run saw them execute; when in doubt everything runs, and a
//! change no graph reaches selects nothing, each saying so.

use std::path::PathBuf;
use std::process::{Command, Output};

mod common;
use common::crucible;

const DECLARED: &str =
    r#"{"php": {"bootstrap": "vendor/autoload.php", "source": ["app"], "environment": [".env"]}}"#;

/// A project with `App\Thing`, `App\Wrapper` (which uses it) and `App\Other`,
/// Composer's autoloader for them, and the test files given.
fn project(test: &str, declared: &str, tests: &[(&str, &str)]) -> PathBuf {
    let root = common::root("select", test, &["app", "tests"]);
    let class = |name: &str, body: &str| {
        format!(
            "<?php\n\ndeclare(strict_types=1);\n\nnamespace App;\n\nfinal class {name}\n{{\n{body}\n}}\n"
        )
    };
    std::fs::write(
        root.join("app/Thing.php"),
        class("Thing", "    public function size(int $n): string\n    {\n        if ($n > 10) {\n            return 'large';\n        }\n\n        return 'small';\n    }"),
    )
    .unwrap();
    std::fs::write(
        root.join("app/Wrapper.php"),
        class("Wrapper", "    public function size(): string\n    {\n        return (new Thing())->size(1);\n    }"),
    )
    .unwrap();
    std::fs::write(
        root.join("app/Other.php"),
        class("Other", "    public const NAME = 'other';"),
    )
    .unwrap();
    std::fs::write(
        root.join("composer.json"),
        r#"{"autoload": {"psr-4": {"App\\": "app/"}}}"#,
    )
    .unwrap();
    let value: serde_json::Value = serde_json::from_str(declared).unwrap();
    common::write_config(&root, &value);
    for (name, body) in tests {
        std::fs::write(
            root.join("tests").join(name),
            format!("# {name}\n\n```php\n{body}\n```\n"),
        )
        .unwrap();
    }
    let dumped = common::composer()
        .arg("dump-autoload")
        .arg("--quiet")
        .current_dir(&root)
        .status();
    assert!(
        dumped.is_ok_and(|status| status.success()),
        "composer dump-autoload writes the autoloader"
    );
    root
}

const THROUGH_WRAPPER: (&str, &str) = (
    "Wrapper.crucible.md",
    "use App\\Wrapper;\n\nit('is small', function (): void { expect((new Wrapper())->size())->toBe('small'); });",
);
const OTHER: (&str, &str) = (
    "Other.crucible.md",
    "it('is named', function (): void { expect(\\App\\Other::NAME)->toBe('other'); });",
);
/// Reaches `App\Thing` only by a string, which no class graph sees.
const BY_STRING: (&str, &str) = (
    "ByString.crucible.md",
    "it('is large', function (): void { $class = 'App\\\\' . 'Thing'; expect((new $class())->size(11))->toBe('large'); });",
);

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn a_related_file_runs_the_test_files_whose_classes_reach_it() {
    let root = project("related", DECLARED, &[THROUGH_WRAPPER, OTHER]);
    let output = crucible(&root, &["--related", "app/Thing.php"]);
    let said = stdout(&output);
    std::fs::remove_dir_all(&root).unwrap();

    assert!(
        said.contains("crucible: 1 of 2 test files reach the change\n"),
        "{said}"
    );
    assert!(said.contains("1 tests in 1 files"), "{said}");
    assert_eq!(Some(0), output.status.code(), "{said}");
}

#[test]
fn a_change_no_graph_reaches_is_named_and_selects_nothing() {
    let root = project("unreached", DECLARED, &[THROUGH_WRAPPER]);
    std::fs::write(root.join("notes.txt"), "a note").unwrap();
    let output = crucible(&root, &["--related", "notes.txt"]);
    let said = stdout(&output);
    std::fs::remove_dir_all(&root).unwrap();

    assert!(
        said.contains("1 changes no graph reaches select nothing: notes.txt"),
        "{said}"
    );
    assert!(
        said.contains("No tests are affected by the given changes."),
        "{said}"
    );
    assert_eq!(Some(0), output.status.code());
}

#[test]
fn an_impact_rule_selects_its_test_paths_for_a_change_under_its_folder() {
    let declared = DECLARED.replace(
        "\"environment\"",
        "\"impact\": {\"resources/\": [\"tests/Other.crucible.md\"], \"public\": [\"tests/Nothing\"]}, \"environment\"",
    );
    let root = project("impact", &declared, &[THROUGH_WRAPPER, OTHER]);
    std::fs::create_dir_all(root.join("resources/css")).unwrap();
    std::fs::create_dir_all(root.join("public")).unwrap();
    std::fs::write(root.join("resources/css/app.css"), "a {}").unwrap();
    std::fs::write(root.join("resourcesque.txt"), "beside it, not under it").unwrap();
    std::fs::write(root.join("public/robots.txt"), "").unwrap();
    let output = crucible(
        &root,
        &[
            "--related",
            "resources/css/app.css",
            "--related",
            "resourcesque.txt",
            "--related",
            "public/robots.txt",
        ],
    );
    let said = stdout(&output);
    std::fs::remove_dir_all(&root).unwrap();

    assert!(said.contains("2 impact rules"), "{said}");
    assert!(
        said.contains("crucible: 1 of 2 test files reach the change\n"),
        "{said}"
    );
    assert!(said.contains("1 tests in 1 files, "), "{said}");
    // Only a file under the folder is the rule's; one beside it is still unreached.
    assert!(
        said.contains("1 changes no graph reaches select nothing: resourcesque.txt"),
        "{said}"
    );
    // A rule whose paths hold no test says so, so it cannot rot into selecting nothing.
    assert!(
        said.contains("the impact rule for public selects tests/Nothing, which holds no test file"),
        "{said}"
    );
    assert_eq!(Some(0), output.status.code(), "{said}");
}

#[test]
fn a_deleted_file_or_an_environment_file_runs_everything() {
    let root = project("widen", DECLARED, &[THROUGH_WRAPPER, OTHER]);
    std::fs::write(root.join(".env"), "A=1").unwrap();
    let deleted = stdout(&crucible(&root, &["--related", "app/Gone.php"]));
    let environment = stdout(&crucible(&root, &["--related", ".env"]));
    let lock = stdout(&crucible(&root, &["--related", "composer.json"]));
    std::fs::remove_dir_all(&root).unwrap();

    assert!(
        deleted.contains("every test runs: app/Gone.php was deleted"),
        "{deleted}"
    );
    assert!(
        environment.contains("every test runs: .env changed, and every test reads it"),
        "{environment}"
    );
    assert!(
        lock.contains("every test runs: composer.json changed"),
        "{lock}"
    );
    assert!(lock.contains("2 tests in 2 files"), "{lock}");
}

#[test]
fn changed_asks_git_for_the_change_untracked_files_with_it() {
    let root = project("changed", DECLARED, &[THROUGH_WRAPPER, OTHER]);
    let git = |args: &[&str]| {
        let status = Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(args)
            .output()
            .unwrap();
        assert!(
            status.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&status.stderr)
        );
    };
    git(&["init", "--quiet"]);
    git(&["add", "."]);
    git(&[
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@t",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "--quiet",
        "-m",
        "start",
    ]);

    let clean = stdout(&crucible(&root, &["--changed"]));
    std::fs::write(
        root.join("app/Other.php"),
        std::fs::read_to_string(root.join("app/Other.php")).unwrap() + "\n",
    )
    .unwrap();
    let edited = stdout(&crucible(&root, &["--changed"]));
    std::fs::write(
        root.join("tests/New.crucible.md"),
        "# New\n\n```php\nit('is new', function (): void { expect(1)->toBe(1); });\n```\n",
    )
    .unwrap();
    let untracked = stdout(&crucible(&root, &["--changed=HEAD"]));
    std::fs::remove_dir_all(&root).unwrap();

    assert!(
        clean.contains("No tests are affected by the given changes."),
        "{clean}"
    );
    assert!(
        edited.contains("1 of 2 test files reach the change"),
        "{edited}"
    );
    assert!(
        untracked.contains("2 of 3 test files reach the change"),
        "{untracked}"
    );
}

#[test]
fn a_filter_that_matches_nothing_fails_the_run() {
    let root = project("no-match", DECLARED, &[OTHER]);
    let output = crucible(&root, &["--filter", "nothing like this"]);
    let said = stdout(&output);
    std::fs::remove_dir_all(&root).unwrap();

    assert!(
        said.contains("No test matches the filter \"nothing like this\"."),
        "{said}"
    );
    assert!(said.contains("1 tests left out by the filter"), "{said}");
    assert_eq!(Some(1), output.status.code());
}

#[test]
fn an_empty_filtered_run_can_be_allowed() {
    let root = project("allow-empty", DECLARED, &[OTHER]);
    let output = crucible(
        &root,
        &[
            "--filter",
            "nothing like this",
            "--no-fail-on-empty-test-suite",
        ],
    );
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(Some(0), output.status.code(), "{}", stdout(&output));
}

#[test]
fn coverage_judges_the_targets_and_its_map_selects_what_no_class_graph_sees() {
    let targets = |min: u32| {
        format!(
            r#"{{"php": {{"bootstrap": "vendor/autoload.php", "source": ["app"], "coverage": {{"App": {{"path": "app", "min": {min}}}}}}}}}"#
        )
    };
    let root = project("coverage", &targets(100), &[BY_STRING, OTHER]);
    let strict = crucible(&root, &["--coverage"]);
    let static_only = stdout(&crucible(&root, &["--related", "app/Wrapper.php"]));
    let observed = stdout(&crucible(&root, &["--related", "app/Thing.php"]));
    let value: serde_json::Value = serde_json::from_str(&targets(50)).unwrap();
    common::write_config(&root, &value);
    let lenient = crucible(&root, &["--coverage"]);
    let map = std::fs::read_to_string(root.join(".crucible.cache/coverage-map.json")).unwrap();
    let lines: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(root.join(".crucible.cache/coverage-lines.json")).unwrap(),
    )
    .unwrap();
    let length = std::fs::read_to_string(root.join("app/Thing.php"))
        .unwrap()
        .lines()
        .count() as u64;
    std::fs::remove_dir_all(&root).unwrap();

    // Xdebug reports the file's own return one line past its end; no line of it is counted.
    let last = lines["executable"]["app/Thing.php"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(serde_json::Value::as_u64)
        .max();
    assert!(
        last.is_some_and(|line| line <= length),
        "{last:?} past {length} lines"
    );

    let said = stdout(&strict);
    assert!(
        said.contains("app/Thing.php  15"),
        "the line `small` is returned on is missed: {said}"
    );
    assert!(said.contains("under its floor of 100.00%"), "{said}");
    assert!(
        said.contains("1 source files no test loaded, not counted: app/Wrapper.php"),
        "{said}"
    );
    assert_eq!(Some(1), strict.status.code(), "{said}");
    assert_eq!(Some(0), lenient.status.code(), "{}", stdout(&lenient));
    assert!(
        map.contains(r#""tests/ByString.crucible.md":["app/Thing.php"]"#),
        "{map}"
    );

    assert!(
        static_only.contains("No tests are affected by the given changes."),
        "{static_only}"
    );
    assert!(
        observed.contains("1 of 2 test files reach the change"),
        "{observed}"
    );
}
