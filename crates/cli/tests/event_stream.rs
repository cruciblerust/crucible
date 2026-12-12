//! The live event stream, end to end: the built binary on a fresh crate (D-034).

use std::fs;
use std::path::Path;
use std::process::Command;

/// A library with one passing, one failing and one ignored test.
fn project(root: &Path) {
    fs::create_dir_all(root.join("src")).expect("src");
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"stream\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n",
    )
    .expect("manifest");
    fs::write(
        root.join("src/lib.rs"),
        "#[cfg(test)]\nmod tests {\n    #[test] fn adds() {}\n    #[test] fn fails() { panic!(\"no\") }\n    #[test] #[ignore] fn later() {}\n}\n",
    )
    .expect("source");
}

#[test]
fn a_run_writes_its_events_as_they_happen() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = directory.path();
    project(root);

    let status = Command::new(env!("CARGO_BIN_EXE_cargo-crucible"))
        .args([
            "crucible",
            "--executor",
            "cargo",
            "--format",
            "agent",
            "--log-events-json",
            "events/run.ndjson",
            "--log-events-text",
            "events/run.txt",
        ])
        .current_dir(root)
        .env_remove("CI")
        .stdout(std::process::Stdio::null())
        .status()
        .expect("cargo-crucible");
    assert_eq!(Some(1), status.code(), "one test fails");

    let ndjson = fs::read_to_string(root.join("events/run.ndjson")).expect("ndjson stream");
    let events: Vec<serde_json::Value> = ndjson
        .lines()
        .map(|line| serde_json::from_str(line).expect("one JSON object per line"))
        .collect();

    let names: Vec<&str> = events
        .iter()
        .map(|event| event["event"].as_str().expect("name"))
        .collect();
    assert_eq!(
        vec![
            "run:start",
            "test:finish",
            "test:finish",
            "test:finish",
            "step:finish",
            "run:finish"
        ],
        names
    );
    for (index, event) in events.iter().enumerate() {
        assert_eq!(1, event["ver"]);
        assert_eq!(
            index as u64 + 1,
            event["seq"].as_u64().expect("seq"),
            "gapless from 1"
        );
    }

    let mut tests: Vec<(&str, &str)> = events
        .iter()
        .filter(|event| event["event"] == "test:finish")
        .map(|event| {
            (
                event["id"].as_str().expect("id"),
                event["outcome"].as_str().expect("outcome"),
            )
        })
        .collect();
    tests.sort();
    assert_eq!(
        vec![
            ("tests::adds", "pass"),
            ("tests::fails", "fail"),
            ("tests::later", "skip")
        ],
        tests
    );

    assert_eq!("tests", events[4]["name"]);
    assert_eq!("fail", events[4]["outcome"]);
    assert_eq!(
        serde_json::json!({"pass": 1, "fail": 1, "skip": 1}),
        events[5]["counts"]
    );

    let text = fs::read_to_string(root.join("events/run.txt")).expect("text stream");
    assert_eq!(
        "1 run:start\n2 test:finish\n3 test:finish\n4 test:finish\n5 step:finish\n6 run:finish\n",
        text
    );
}
