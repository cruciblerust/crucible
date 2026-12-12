//! The JavaScript tier: a declared Vitest run folded into the run's tests,
//! its outcomes counted with the PHP ones, and never a silent pass.
//!
//! Unix only: they run `sh`, `true` or shell scripts, and link the oracle with a symlink.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

mod common;
use common::{crucible, said};

fn project(test: &str, declaration: &str) -> PathBuf {
    let root = common::root("vitest", test, &["tests"]);
    std::fs::write(
        root.join("crucible.md"),
        format!("```json\n{{\"vitest\": {declaration}}}\n```\n"),
    )
    .unwrap();
    std::fs::write(
        root.join("tests/sum.test.js"),
        "import { expect, it } from 'vitest';\n",
    )
    .unwrap();
    root
}

fn script(root: &Path, name: &str, body: &str) {
    let path = root.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn a_declaration_it_cannot_read_is_refused() {
    let root = project("refused", "\"scripts/vc-test\"");
    let output = crucible(&root, &[]);
    std::fs::remove_dir_all(&root).unwrap();

    assert!(said(&output).contains("crucible.md declares `vitest` as {} or {\"binary\": the runner to start in Vitest's place}"), "{}", said(&output));
    assert_ne!(Some(0), output.status.code());
}

#[test]
fn a_vitest_that_cannot_start_is_an_error() {
    let root = project("absent", "{}");
    let output = crucible(&root, &[]);
    std::fs::remove_dir_all(&root).unwrap();
    let said = said(&output);

    assert!(said.contains("ERROR vitest"), "{said}");
    assert!(
        said.contains("Vitest could not be started") && said.contains("node_modules/.bin/vitest"),
        "{said}"
    );
    assert_eq!(Some(1), output.status.code(), "{said}");
}

#[test]
fn a_vitest_that_writes_no_report_is_an_error_with_what_it_said() {
    let root = project("silent", "{\"binary\": \"vt\"}");
    script(&root, "vt", "echo 'the config would not load' >&2\nexit 3");
    let output = crucible(&root, &[]);
    std::fs::remove_dir_all(&root).unwrap();
    let said = said(&output);

    assert!(
        said.contains(
            "ERROR vitest\n      Vitest wrote no JSON report.\n      the config would not load"
        ),
        "{said}"
    );
    assert_eq!(Some(1), output.status.code(), "{said}");
}

#[test]
fn a_path_that_holds_no_vitest_test_leaves_the_tier_out() {
    let root = project("elsewhere", "{\"binary\": \"vt\"}");
    script(&root, "vt", "exit 3");
    std::fs::create_dir_all(root.join("php")).unwrap();
    std::fs::write(
        root.join("php/One.crucible.md"),
        "# One\n\n```php\nit('runs', function (): void { expect(1)->toBe(1); });\n```\n",
    )
    .unwrap();
    let output = crucible(&root, &["php"]);
    std::fs::remove_dir_all(&root).unwrap();
    let said = said(&output);

    assert!(said.contains("1 tests in 1 files"), "{said}");
    assert_eq!(Some(0), output.status.code(), "{said}");
}

/// vapor-chamber's runner, from the oracle project's own `node_modules`:
/// it reads the suite as Vitest does and writes Vitest's JSON report.
#[test]
#[ignore = "needs CRUCIBLE_ORACLE, a project with vapor-chamber's vc-test in node_modules"]
fn the_report_of_a_real_run_becomes_the_runs_tests() {
    let oracle = PathBuf::from(std::env::var("CRUCIBLE_ORACLE").expect("CRUCIBLE_ORACLE"));
    let root = project("real", "{\"binary\": \"vt\"}");
    std::os::unix::fs::symlink(oracle.join("node_modules"), root.join("node_modules")).unwrap();
    script(
        &root,
        "vt",
        "exec node \"$(dirname \"$0\")/node_modules/vapor-chamber/scripts/vc-test/cli.mjs\" \"$@\"",
    );
    std::fs::write(root.join("package.json"), "{\"type\": \"module\"}\n").unwrap();
    std::fs::write(
        root.join("tests/sum.test.js"),
        "import { describe, expect, it } from 'vitest';\n\
         describe('sum', () => {\n\
         \x20 it('adds one', () => { expect(1 + 1).toBe(2); });\n\
         \x20 it('adds two', () => { expect(1 + 2).toBe(4); });\n\
         \x20 it.skip('waits', () => {});\n\
         \x20 it.todo('subtracts');\n\
         });\n",
    )
    .unwrap();
    let events = root.join("events.jsonl");
    let whole = crucible(&root, &["--events", events.to_str().unwrap()]);
    let stream = std::fs::read_to_string(&events).unwrap_or_default();
    let filtered = crucible(&root, &["--filter", "ADDS one"]);
    std::fs::remove_dir_all(&root).unwrap();
    let said_whole = said(&whole);
    let said_filtered = said(&filtered);

    assert!(
        said_whole.contains("FAIL  tests/sum.test.js::sum adds two"),
        "{said_whole}"
    );
    assert!(
        said_whole.contains("INCOMPLETE tests/sum.test.js::sum subtracts"),
        "{said_whole}"
    );
    assert!(
        said_whole.contains("4 tests in 1 files")
            && said_whole.contains("1 pass, 1 fail, 1 skip, 1 incomplete"),
        "{said_whole}"
    );
    assert_eq!(Some(1), whole.status.code(), "{said_whole}");
    assert!(
        stream.contains(r#""id":"tests/sum.test.js::sum adds one","outcome":"pass""#),
        "{stream}"
    );
    // The filter reaches Vitest, and what it left out is not counted as skipped.
    assert!(
        said_filtered.contains("1 tests in 1 files") && said_filtered.contains("1 pass"),
        "{said_filtered}"
    );
    assert_eq!(Some(0), filtered.status.code(), "{said_filtered}");
}
