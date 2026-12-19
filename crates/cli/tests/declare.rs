//! The crucible binary reads a run's declarations from `crucible.toml` at the
//! project's root (else `tests/crucible.toml`), never inferred from what is
//! installed.

use std::path::PathBuf;
use std::process::{Command, Output};

mod common;

/// A project with `root_toml` as its root `crucible.toml` (none when empty)
/// and one test file.
fn project(test: &str, root_toml: &str, body: &str) -> PathBuf {
    let root = common::root("declare", test, &["tests", "app"]);
    std::fs::write(
        root.join("app/Thing.php"),
        "<?php\n\ndeclare(strict_types=1);\n\nnamespace App;\n\nfinal class Thing {}\n",
    )
    .unwrap();
    if !root_toml.is_empty() {
        std::fs::write(root.join("crucible.toml"), root_toml).unwrap();
    }
    std::fs::write(
        root.join("tests/Case.crucible.md"),
        format!("# Case\n\n```php\n{body}\n```\n"),
    )
    .unwrap();
    root
}

fn run(root: &PathBuf) -> Output {
    let output = Command::new(env!("CARGO_BIN_EXE_cargo-crucible"))
        .arg("--root")
        .arg(root)
        .output()
        .unwrap();
    std::fs::remove_dir_all(root).unwrap();
    output
}

const DECLARED: &str =
    "[php]\ndeclare = [\"phpunit\"]\nsource = [\"app\"]\n\n[php.ini]\nmemory_limit = \"777M\"\n";

#[test]
fn a_run_takes_what_the_root_document_declares_and_says_so() {
    let root = project(
        "declared",
        DECLARED,
        "it('has the declared ini', function (): void { expect(ini_get('memory_limit'))->toBe('777M'); });\n\
         it('has the phpunit names', function (): void { expect(class_exists(PHPUnit\\Framework\\Assert::class))->toBeTrue(); });\n\
         arch('the app is final')->expect('App')->toBeFinal();",
    );
    let output = run(&root);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(
        stdout.starts_with("crucible: declares phpunit; source app; ini memory_limit=777M\n"),
        "{stdout}"
    );
    assert!(stdout.contains(": 3 pass"), "{stdout}");
    assert_eq!(Some(0), output.status.code(), "{stdout}");
}

#[test]
fn a_run_without_the_document_declares_nothing() {
    let root = project(
        "none",
        "",
        "it('has no phpunit names', function (): void { expect(class_exists(PHPUnit\\Framework\\Assert::class))->toBeFalse(); });",
    );
    let output = run(&root);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(
        stdout.starts_with("crucible: declares nothing\n"),
        "{stdout}"
    );
    assert!(stdout.contains(": 1 pass"), "{stdout}");
}

#[test]
fn a_declaration_crucible_does_not_know_refuses_the_run() {
    let root = project(
        "unknown",
        "sources = [\"app\"]\n",
        "it('never runs', function (): void { expect(true)->toBeTrue(); });",
    );
    let output = run(&root);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert_eq!(Some(2), output.status.code());
    assert!(stderr.contains("crucible.toml declares `sources`, which crucible does not know: it knows cacheDirectory, tests, scan, php, js, rust, checks, plugins"), "{stderr}");
}

#[test]
fn the_bootstrap_is_loaded_only_when_declared() {
    let test =
        "it('has the bootstrap', function (): void { expect(defined('BOOTED'))->toBeTrue(); });";
    let declared = project("booted", "[php]\nbootstrap = \"boot.php\"\n", test);
    std::fs::write(
        declared.join("boot.php"),
        "<?php\n\ndefine('BOOTED', true);\n",
    )
    .unwrap();
    let output = run(&declared);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.starts_with("crucible: bootstrap boot.php\n"),
        "{stdout}"
    );
    assert!(stdout.contains(": 1 pass"), "{stdout}");

    let undeclared = project("unbooted", "", test);
    std::fs::create_dir_all(undeclared.join("vendor")).unwrap();
    std::fs::write(
        undeclared.join("vendor/autoload.php"),
        "<?php\n\ndefine('BOOTED', true);\n",
    )
    .unwrap();
    let stdout = String::from_utf8_lossy(&run(&undeclared).stdout).into_owned();
    assert!(stdout.contains(": 1 fail"), "{stdout}");
}

#[test]
fn a_bootstrap_that_is_not_there_refuses_the_run() {
    let root = project(
        "missing",
        "[php]\nbootstrap = \"vendor/autoload.php\"\n",
        "it('never runs', function (): void {});",
    );
    let output = run(&root);

    assert_eq!(Some(2), output.status.code());
    assert!(String::from_utf8_lossy(&output.stderr).contains(
        "crucible.toml declares the bootstrap `vendor/autoload.php`, which is not there"
    ));
}

#[test]
fn a_malformed_toml_refuses_the_run() {
    let root = project(
        "malformed",
        "[php]\nsource = [app\n",
        "it('never runs', function (): void { expect(true)->toBeTrue(); });",
    );
    let output = run(&root);

    assert_eq!(Some(2), output.status.code());
    assert!(String::from_utf8_lossy(&output.stderr).contains("is not valid TOML"));
}

#[test]
fn a_root_crucible_md_is_not_a_configuration() {
    let root = project(
        "old",
        "",
        "it('has no phpunit names', function (): void { expect(class_exists(PHPUnit\\Framework\\Assert::class))->toBeFalse(); });",
    );
    std::fs::write(
        root.join("crucible.md"),
        "---\ndeclare: [phpunit]\nsource: [app]\n---\n\n```json\n{\"declare\": [\"phpunit\"], \"source\": [\"app\"]}\n```\n",
    )
    .unwrap();
    let output = run(&root);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(
        stdout.starts_with("crucible: declares nothing\n"),
        "{stdout}"
    );
    assert!(stdout.contains(": 1 pass"), "{stdout}");
    assert!(
        stderr.contains("warning: root crucible.md still has run declaration keys")
            && stderr.contains("crucible.toml"),
        "{stderr}"
    );
}

#[test]
fn inline_php_tests_are_opt_in() {
    let source = "<?php\n\ndeclare(strict_types=1);\n\nnamespace App;\n\nfinal class Math\n{\n    /**\n     * @crucible expect(2)->toBe(2)\n     */\n    public static function two(): int\n    {\n        return 2;\n    }\n}\n";
    let make = |test: &str, compat: &str| {
        let root = common::root("declare", test, &["tests", "app"]);
        std::fs::write(root.join("app/Math.php"), source).unwrap();
        std::fs::write(
            root.join("tests/Case.crucible.md"),
            "# Case\n\n```php\nit('markdown side', function (): void { expect(1)->toBe(1); });\n```\n",
        )
        .unwrap();
        std::fs::write(
            root.join("crucible.toml"),
            format!("tests = [\"tests\"]\n[php]\nsource = [\"app\"]\n{compat}"),
        )
        .unwrap();
        root
    };

    let root = make("off", "");
    let output = run(&root);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("1 tests in 1 files"), "{stdout}");
    assert!(!stdout.contains("Math"), "{stdout}");
    assert_eq!(Some(0), output.status.code(), "{stdout}");

    let root = make("on", "[scan]\nphp = [\"app/**/*.php\"]\n");
    let output = run(&root);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("2 tests in 2 files"), "{stdout}");
    assert_eq!(Some(0), output.status.code(), "{stdout}");
}
