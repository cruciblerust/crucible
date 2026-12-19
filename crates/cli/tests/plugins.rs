//! The lib's process plugins on the PHP side, declared in the root
//! `crucible.toml`: a subscriber fed the event stream, a progress view whose
//! stdout is the run's while it goes, and a report-format plugin handed the
//! run report's JSON.

mod common;
use common::{crucible, said, says};

const TESTS: &str =
    "# A\n\n```php\nit('adds', function (): void { expect(1 + 1)->toBe(2); });\n```\n";

/// `[plugins]`, the root `crucible.toml` declares.
fn project(test: &str, plugins: &str) -> std::path::PathBuf {
    let root = common::root("plugins", test, &["tests"]);
    std::fs::write(root.join("tests/A.crucible.md"), TESTS).unwrap();
    let value: serde_json::Value =
        serde_json::from_str(&format!("{{\"plugins\": {plugins}}}")).unwrap();
    common::write_config(&root, &value);
    root
}

const PLUGINS: &str = r#"{
    "tap": {"kind": "subscriber", "argv": ["sh", "-c", "cat > tap.ndjson"]},
    "copy": {"kind": "report-format", "argv": ["sh", "-c", "cat > {output}"], "description": "The JSON as it is"},
    "count": {"kind": "progress-view", "argv": ["sh", "-c", "echo events: $(wc -l)"]}
}"#;

#[test]
fn a_subscriber_reads_the_whole_stream_and_a_report_plugin_the_report() {
    let root = project("feeds", PLUGINS);
    let output = crucible(
        &root,
        &["--subscriber", "tap", "--report", "copy=out/run.json"],
    );
    let tap = std::fs::read_to_string(root.join("tap.ndjson")).unwrap();
    let copied = std::fs::read_to_string(root.join("out/run.json")).unwrap();
    std::fs::remove_dir_all(&root).unwrap();
    let said = said(&output);

    says(&said, &["crucible: 3 plugins", "1 tests in 1 files"]);
    let events: Vec<String> = tap
        .lines()
        .map(|line| {
            serde_json::from_str::<serde_json::Value>(line).unwrap()["event"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect();
    assert_eq!(
        Some("run:start"),
        events.first().map(String::as_str),
        "{tap}"
    );
    assert_eq!(
        Some("run:finish"),
        events.last().map(String::as_str),
        "{tap}"
    );
    assert!(events.iter().any(|event| event == "test:finish"), "{tap}");
    let report: serde_json::Value = serde_json::from_str(&copied).unwrap();
    assert_eq!("tests", report["steps"][0]["name"]);
    assert_eq!(Some(0), output.status.code(), "{said}");
}

#[test]
fn a_progress_view_is_done_before_the_run_says_what_it_came_to() {
    let root = project("view", PLUGINS);
    let output = crucible(&root, &["--view", "count"]);
    std::fs::remove_dir_all(&root).unwrap();
    let said = said(&output);

    let view = said.find("events: ").expect(&said);
    let summary = said.find("1 tests in 1 files").expect(&said);
    assert!(view < summary, "{said}");
    assert_eq!(Some(0), output.status.code(), "{said}");
}

#[test]
fn what_no_plugin_can_do_is_refused() {
    let root = project("refused", PLUGINS);
    for (args, why) in [
        (
            &["--subscriber", "copy"][..],
            "no subscriber `copy`: crucible.toml declares plugins under `plugins`, and tap are",
        ),
        (
            &["--view", "count", "--format", "json"][..],
            "the progress view `count` writes on stdout while the run goes; leave out --format",
        ),
        (
            &["--report", "html=x.html"][..],
            "no format or report-format plugin \"html\"",
        ),
    ] {
        let output = crucible(&root, args);
        let said = said(&output);
        says(&said, &[why]);
        assert_eq!(Some(2), output.status.code(), "{said}");
    }
    std::fs::remove_dir_all(&root).unwrap();

    let root = project("kind", r#"{"p": {"kind": "reporter", "argv": ["x"]}}"#);
    let output = crucible(&root, &[]);
    std::fs::remove_dir_all(&root).unwrap();
    let said = said(&output);
    says(
        &said,
        &["crucible.toml: the plugin `p` has an unknown kind `reporter`"],
    );
    assert_eq!(Some(2), output.status.code(), "{said}");
}
