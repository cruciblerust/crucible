//! PHPStan type tests written in Crucible Markdown (`*.crucible.md` with a
//! `types` fence): discovery and run integration. Real PHPStan is an oracle;
//! without vendor/bin/phpstan the run reports the missing tool as the types
//! suite's error.
mod common;
use common::{crucible, said, says};

#[test]
fn type_tests_are_configured_discovered_and_report_missing_phpstan() {
    let root = common::root("types", "missing", &["tests/Types"]);
    std::fs::write(
        root.join("crucible.md"),
        "# The run\n\n```json\n{\"typeTests\": \"tests/Types\"}\n```\n",
    )
    .unwrap();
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
