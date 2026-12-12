//! The crucible binary reads a run's declarations from the `crucible.md` at
//! the project's root: one `json` fence, never inferred from what is installed.

use std::path::PathBuf;
use std::process::{Command, Output};

mod common;

/// A project with `root_doc` as its root `crucible.md` (none when empty) and
/// one test file.
fn project(test: &str, root_doc: &str, body: &str) -> PathBuf {
    let root = common::root("declare", test, &["tests", "app"]);
    std::fs::write(
        root.join("app/Thing.php"),
        "<?php\n\ndeclare(strict_types=1);\n\nnamespace App;\n\nfinal class Thing {}\n",
    )
    .unwrap();
    if !root_doc.is_empty() {
        std::fs::write(root.join("crucible.md"), root_doc).unwrap();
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

const DECLARED: &str = "# The run\n\nWhat this project's runs declare.\n\n```json\n\
{\n  \"declare\": [\"phpunit\"],\n  \"source\": [\"app\"],\n  \"ini\": {\"memory_limit\": \"777M\"}\n}\n```\n";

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
        "# The run\n\n```json\n{\"sources\": [\"app\"]}\n```\n",
        "it('never runs', function (): void { expect(true)->toBeTrue(); });",
    );
    let output = run(&root);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert_eq!(Some(2), output.status.code());
    assert!(stderr.contains("crucible.md declares `sources`, which crucible does not know: it knows bootstrap, declare, source, ini"), "{stderr}");
}

#[test]
fn the_bootstrap_is_loaded_only_when_declared() {
    let test =
        "it('has the bootstrap', function (): void { expect(defined('BOOTED'))->toBeTrue(); });";
    let declared = project(
        "booted",
        "# The run\n\n```json\n{\"bootstrap\": \"boot.php\"}\n```\n",
        test,
    );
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
        "# The run\n\n```json\n{\"bootstrap\": \"vendor/autoload.php\"}\n```\n",
        "it('never runs', function (): void {});",
    );
    let output = run(&root);

    assert_eq!(Some(2), output.status.code());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(
            "crucible.md declares the bootstrap `vendor/autoload.php`, which is not there"
        )
    );
}

#[test]
fn two_declaration_blocks_refuse_the_run() {
    let root = project(
        "two",
        "# The run\n\n```json\n{}\n```\n\n```json\n{}\n```\n",
        "it('never runs', function (): void { expect(true)->toBeTrue(); });",
    );
    let output = run(&root);

    assert_eq!(Some(2), output.status.code());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("crucible.md holds 2 json blocks; a run's declarations are one")
    );
}
