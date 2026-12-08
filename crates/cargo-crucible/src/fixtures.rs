//! What the tests build a project from: a package, a workspace, files and a
//! repository, each written the one way.

use std::fs;
use std::path::Path;
use std::process::Command;

use crate::report::{Report, Step};

/// The manifest of a package named `fixture`.
pub const MANIFEST: &str =
    "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";

/// A package named `fixture` at `root`: its manifest with `metadata` after
/// it, and `src/lib.rs` holding `library`.
pub fn package(root: &Path, metadata: &str, library: &str) {
    files(
        root,
        &[
            ("Cargo.toml", &format!("{MANIFEST}{metadata}")),
            ("src/lib.rs", library),
        ],
    );
}

/// A workspace at `root` with one member package at `member`, named by its
/// last folder, and `metadata` after the workspace's own table.
pub fn workspace(root: &Path, member: &str, metadata: &str, library: &str) {
    let name = member.rsplit('/').next().unwrap_or(member);
    files(
        root,
        &[
            (
                "Cargo.toml",
                &format!("[workspace]\nmembers = [\"{member}\"]\nresolver = \"3\"\n{metadata}"),
            ),
            (
                &format!("{member}/Cargo.toml"),
                &format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n"),
            ),
            (&format!("{member}/src/lib.rs"), library),
        ],
    );
}

/// Each file under `root` with its text, its folders made first.
pub fn files(root: &Path, files: &[(&str, &str)]) {
    for (path, text) in files {
        let path = root.join(path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("folder");
        }
        fs::write(&path, text).expect("file");
    }
}

/// A repository at `root` with everything in it committed.
pub fn commit_all(root: &Path) {
    git(root, &["init", "-q"]);
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "fixture"]);
}

pub fn git(root: &Path, args: &[&str]) {
    let status = Command::new("git")
        .arg("-C")
        .arg(root)
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.com",
        ])
        .args(args)
        .status()
        .expect("git runs");

    assert!(status.success(), "git {args:?}");
}

/// A report of `steps`.
pub fn report(steps: Vec<Step>) -> Report {
    let mut report = Report::new("cargo crucible");
    report.steps = steps;
    report
}

/// A report whose tests passed and whose cpd check found a clone.
pub fn a_pass_and_a_failure() -> Report {
    report(vec![
        Step::passed("tests", Some(0), 2),
        Step::failed("cpd", Some(1), "a clone", 3),
    ])
}
