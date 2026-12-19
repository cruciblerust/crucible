//! PHPStan type tests written in Crucible Markdown (`*.crucible.md` with a
//! `types` fence): discovery and run integration. Real PHPStan is an oracle;
//! without vendor/bin/phpstan the run reports the missing tool as the types
//! suite's error.
mod common;
use common::{crucible, said, says};

#[test]
fn type_tests_are_discovered_from_types_fences_and_report_missing_phpstan() {
    let root = common::root("types", "missing", &["tests/Types"]);
    std::fs::write(
        root.join("tests/Types/Ids.crucible.md"),
        "# Types\n\n```types\nassertType('int', 1);\n```\n",
    )
    .unwrap();
    let output = crucible(&root, &[]);
    let text = said(&output);
    let _ = std::fs::remove_dir_all(&root);
    says(
        &text,
        &[
            "ERROR types::phpstan",
            "PHPStan is not installed at",
            "1 error",
        ],
    );
    assert_eq!(Some(1), output.status.code(), "{text}");
}

#[test]
fn a_type_tests_declaration_is_no_longer_configuration() {
    let root = common::root("types", "old-key", &["tests"]);
    std::fs::write(root.join("crucible.toml"), "typeTests = \"tests/Types\"\n").unwrap();
    let output = crucible(&root, &[]);
    let text = said(&output);
    let _ = std::fs::remove_dir_all(&root);
    says(
        &text,
        &["crucible.toml declares `typeTests`, which was removed: `types` fences self-select"],
    );
    assert_eq!(Some(2), output.status.code(), "{text}");
}
