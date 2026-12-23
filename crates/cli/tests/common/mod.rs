//! What the binary's tests share: a project folder of a test's own, the binary run on it, and
//! what it said. Each test file uses what it needs of it.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// An empty project folder for `test` of the test file `file`, with `folders` made in it.
pub fn root(file: &str, test: &str, folders: &[&str]) -> PathBuf {
    let root =
        std::env::temp_dir().join(format!("crucible-cli-{file}-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for folder in folders {
        std::fs::create_dir_all(root.join(folder)).unwrap();
    }
    root
}

/// The binary run on `root` with `args`.
pub fn crucible(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cargo-crucible"))
        .arg("--root")
        .arg(root)
        .args(args)
        .output()
        .unwrap()
}

/// What the binary printed, stdout then stderr.
pub fn said(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// `said` holds each of `lines`, the first it lacks named with all it said.
pub fn says(said: &str, lines: &[&str]) {
    for line in lines {
        assert!(said.contains(line), "no {line:?} in:\n{said}");
    }
}

pub fn finished_events(stream: &str) -> Vec<serde_json::Value> {
    stream
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .filter(|event| event["event"] == "test:finish")
        .collect()
}

/// Composer, as each system names it: `composer.bat` on Windows, where the
/// command is a batch file `Command` does not find under its bare name.
#[allow(dead_code)]
pub fn composer() -> std::process::Command {
    std::process::Command::new(if cfg!(windows) {
        "composer.bat"
    } else {
        "composer"
    })
}

/// Write `crucible.toml` at the project root from a JSON value, for tests that
/// build their declarations as JSON.
pub fn write_config(root: &Path, value: &serde_json::Value) {
    let text = toml::to_string(value).expect("config serializes to TOML");
    std::fs::write(root.join("crucible.toml"), text).expect("write crucible.toml");
}
