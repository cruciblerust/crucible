//! The lib's run report on the PHP side: `--format` prints it on stdout, the
//! run's own text going to stderr then, and `--report FORMAT=PATH` writes it.
//! Each check is a step, the tests are one.

mod common;
use common::{crucible, said, says};

const TESTS: &str = "# A\n\n```php\n\
it('adds', function (): void { expect(1 + 1)->toBe(2); });\n\
it('sums', function (): void { expect(1 + 1)->toBe(3); });\n```\n";

fn project(test: &str) -> std::path::PathBuf {
    let root = common::root("run_report", test, &["tests"]);
    std::fs::write(root.join("tests/A.crucible.md"), TESTS).unwrap();
    std::fs::write(
        root.join("crucible.md"),
        "# The run\n\n```json\n{\"checks\": {\"quiet\": {\"command\": [\"true\"]}}}\n```\n",
    )
    .unwrap();
    root
}

#[test]
fn json_on_stdout_holds_each_check_and_the_tests() {
    let root = project("json");
    let output = crucible(&root, &["--jobs", "1", "--format", "json"]);
    std::fs::remove_dir_all(&root).unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    let report: serde_json::Value = serde_json::from_str(&stdout).expect(&stdout);
    assert_eq!("cargo-crucible", report["command"]);
    let steps: Vec<(&str, &str)> = report["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| {
            (
                step["name"].as_str().unwrap(),
                step["outcome"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(vec![("check quiet", "passed"), ("tests", "failed")], steps);
    assert!(
        report["steps"][1]["detail"]
            .as_str()
            .unwrap()
            .contains("FAIL  tests/A.crucible.md::it sums"),
        "{stdout}"
    );
    // The run's own text, on stderr; the exit code is the run's.
    says(&stderr, &["crucible: ", "2 tests in 1 files"]);
    assert_eq!(Some(1), output.status.code(), "{stdout}{stderr}");
}

#[test]
fn a_report_file_leaves_stdout_the_runs() {
    let root = project("files");
    let output = crucible(
        &root,
        &[
            "--jobs",
            "1",
            "--report",
            "junit=out/junit.xml",
            "--report",
            "sarif=out/run.sarif",
        ],
    );
    let junit = std::fs::read_to_string(root.join("out/junit.xml")).unwrap();
    let sarif = std::fs::read_to_string(root.join("out/run.sarif")).unwrap();
    std::fs::remove_dir_all(&root).unwrap();
    let said = said(&output);

    says(
        &String::from_utf8_lossy(&output.stdout),
        &["crucible: ", "2 tests in 1 files"],
    );
    says(
        &junit,
        &[
            r#"<testcase name="check quiet" classname="cargo-crucible""#,
            r#"<testcase name="tests" classname="cargo-crucible""#,
            "<failure",
        ],
    );
    let sarif: serde_json::Value = serde_json::from_str(&sarif).unwrap();
    assert_eq!("cargo-crucible", sarif["runs"][0]["tool"]["driver"]["name"]);
    assert_eq!(Some(1), output.status.code(), "{said}");
}

#[test]
fn an_unknown_format_is_refused_with_the_formats() {
    let root = project("unknown");
    let output = crucible(&root, &["--format", "html"]);
    std::fs::remove_dir_all(&root).unwrap();
    let said = said(&output);

    says(
        &said,
        &[
            "no format \"html\": the formats are human, agent, json, markdown, junit, sarif, ndjson, pdf",
        ],
    );
    assert_eq!(Some(2), output.status.code(), "{said}");
}
