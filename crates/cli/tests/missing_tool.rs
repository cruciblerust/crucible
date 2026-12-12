//! A check whose tool is not installed is `missing`, end to end (D-037).
#![cfg(unix)]

use std::fs;
use std::path::PathBuf;
use std::process::Command;

/// The toolchain's own `bin`: cargo and rustc, but no cargo plugin.
fn toolchain_bin() -> PathBuf {
    let output = Command::new("rustc")
        .args(["--print", "sysroot"])
        .output()
        .expect("rustc");
    PathBuf::from(String::from_utf8(output.stdout).expect("utf-8").trim()).join("bin")
}

/// Run the binary on a bare crate with cargo and rustc but no cargo plugin.
fn without_plugins(args: &[&str]) -> (String, Option<i32>) {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = directory.path().join("project");
    let cargo_home = directory.path().join("cargo-home");
    fs::create_dir_all(root.join("src")).expect("src");
    fs::create_dir_all(&cargo_home).expect("cargo home");
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"bare\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n",
    )
    .expect("manifest");
    fs::write(root.join("src/lib.rs"), "pub fn one() -> i32 { 1 }\n").expect("source");

    let path = format!("{}:/usr/bin:/bin", toolchain_bin().display());
    let output = Command::new(env!("CARGO_BIN_EXE_cargo-crucible"))
        .arg("crucible")
        .args(args)
        .current_dir(&root)
        .env("PATH", path)
        .env("CARGO_HOME", &cargo_home)
        .env_remove("CI")
        .output()
        .expect("cargo-crucible");

    (
        String::from_utf8(output.stdout).expect("utf-8"),
        output.status.code(),
    )
}

#[test]
fn a_check_without_its_tool_says_which_tool_is_missing() {
    let (agent, code) = without_plugins(&[
        "--no-tests",
        "--check",
        "coverage,cpd,mutants",
        "--format",
        "agent",
    ]);

    for (step, install) in [
        ("coverage", "cargo install cargo-llvm-cov"),
        ("cpd", "cargo install cargo-cpd"),
        ("mutants", "cargo install cargo-mutants"),
    ] {
        let line = agent
            .lines()
            .find(|line| line.starts_with(&format!("STEP name={step} ")))
            .unwrap_or_else(|| panic!("no {step} step in:\n{agent}"));
        assert!(line.contains("outcome=missing"), "{line}");
        assert!(line.contains(install), "{line}");
        assert!(!line.contains("no such command"), "{line}");
    }

    assert!(
        agent.contains("SUMMARY status=missing steps=3 failed=0 errored=0 missing=3"),
        "{agent}"
    );
    assert_eq!(Some(2), code, "{agent}");
}

#[test]
fn an_executor_without_its_tool_is_missing_in_the_report() {
    let (agent, code) = without_plugins(&["--executor", "nextest", "--format", "agent"]);

    let line = agent
        .lines()
        .find(|line| line.starts_with("STEP name=nextest "))
        .unwrap_or_else(|| panic!("no nextest step in:\n{agent}"));
    assert!(line.contains("outcome=missing"), "{line}");
    assert!(
        line.contains("cargo install cargo-nextest --locked"),
        "{line}"
    );
    assert!(agent.contains("SUMMARY status=missing"), "{agent}");
    assert_eq!(Some(2), code, "{agent}");
}
