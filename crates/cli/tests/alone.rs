//! The crucible binary on a project of the test's own: a file that calls
//! `alone()` runs while no other file runs.

use std::path::PathBuf;
use std::process::Command;

mod common;

/// A project of `.crucible.md` files under `tests`, in a folder of the test's own.
fn project(test: &str, files: &[(&str, String)]) -> PathBuf {
    let root = common::root("alone", test, &["tests"]);
    for (name, body) in files {
        std::fs::write(
            root.join("tests").join(name),
            format!("# {name}\n\n```php\n{body}\n```\n"),
        )
        .unwrap();
    }
    root
}

/// A test that marks the folder while it runs and fails if it ever sees the
/// alone file's mark.
fn other(name: &str) -> String {
    format!(
        "it('{name}', function (): void {{\n\
         touch(__DIR__ . '/inside-{name}');\n\
         expect(file_exists(__DIR__ . '/alone'))->toBeFalse();\n\
         usleep(300_000);\n\
         expect(file_exists(__DIR__ . '/alone'))->toBeFalse();\n\
         unlink(__DIR__ . '/inside-{name}');\n\
         }});"
    )
}

#[test]
fn a_file_that_runs_alone_runs_while_no_other_file_does() {
    let alone = "alone();\n\
                 it('holds the run', function (): void {\n\
                 touch(__DIR__ . '/alone');\n\
                 expect(glob(__DIR__ . '/inside-*'))->toBe([]);\n\
                 usleep(300_000);\n\
                 expect(glob(__DIR__ . '/inside-*'))->toBe([]);\n\
                 unlink(__DIR__ . '/alone');\n\
                 });"
    .to_owned();
    let root = project(
        "alone",
        &[
            ("Alone.crucible.md", alone),
            ("B.crucible.md", other("b")),
            ("C.crucible.md", other("c")),
        ],
    );

    let output = Command::new(env!("CARGO_BIN_EXE_cargo-crucible"))
        .arg("--root")
        .arg(&root)
        .arg("--jobs")
        .arg("3")
        .output()
        .unwrap();
    std::fs::remove_dir_all(&root).unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("3 tests in 3 files") && stdout.contains(": 3 pass"),
        "{stdout}"
    );
    assert_eq!(Some(0), output.status.code(), "{stdout}");
}
