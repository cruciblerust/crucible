//! A cargo run writes each test to the history, end to end (D-054).

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

/// A library with one passing, one ignored and one failing test, and an
/// integration test: four results across two binaries and a doctest step.
fn project(root: &Path) {
    fs::create_dir_all(root.join("src")).expect("src");
    fs::create_dir_all(root.join("tests")).expect("tests");
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"history\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n",
    )
    .expect("manifest");
    fs::write(
        root.join("src/lib.rs"),
        "#[cfg(test)]\nmod tests {\n    #[test] fn quick() {}\n    #[test] #[ignore] fn later() {}\n    #[test] fn broken() { panic!(\"no\") }\n}\n",
    )
    .expect("source");
    fs::write(root.join("tests/outside.rs"), "#[test]\nfn outside() {}\n").expect("test");
}

#[test]
fn a_cargo_run_records_each_test_under_its_package_and_target() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = directory.path();
    project(root);

    let status = Command::new(env!("CARGO_BIN_EXE_cargo-crucible"))
        .args(["crucible", "--executor", "cargo", "--format", "agent"])
        .current_dir(root)
        .env_remove("CI")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .expect("cargo-crucible");
    assert_eq!(Some(1), status.code(), "one test fails");

    let text = fs::read_to_string(root.join("target/crucible/history.json")).expect("history");
    let recorded: serde_json::Value = serde_json::from_str(&text).expect("json");
    let outcomes = |id: &str| {
        recorded["tests"][id]["outcomes"]
            .as_array()
            .unwrap_or_else(|| panic!("no {id} in {recorded}"))
            .iter()
            .map(|outcome| outcome.as_str().expect("outcome"))
            .collect::<Vec<_>>()
    };

    assert_eq!(vec!["passed"], outcomes("history/lib::tests::quick"));
    assert_eq!(vec!["skipped"], outcomes("history/lib::tests::later"));
    assert_eq!(vec!["failed"], outcomes("history/lib::tests::broken"));
    assert_eq!(vec!["passed"], outcomes("history/test:outside::outside"));
}
