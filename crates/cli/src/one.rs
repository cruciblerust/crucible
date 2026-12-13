//! The one command, `cargo-crucible`: the PHP side or the Rust side.
//!
//! `cargo crucible ...` is always the Rust side: Cargo runs it as
//! `cargo-crucible crucible ...`. The bare command reads its project, the
//! root the PHP side would take (`--root DIR`, else the working directory): a
//! root `crucible.md` or `composer.json` is PHP's; a root with only a
//! `Cargo.toml` is Rust's; a root with neither is PHP's.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// Which side runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Php,
    Rust,
}

/// The side for a command line, `args[0]` the program, run from `here`.
pub fn side(args: &[String], here: &Path) -> Side {
    // Cargo runs `cargo-crucible crucible ...` for `cargo crucible ...`.
    if args.get(1).map(String::as_str) == Some("crucible") {
        return Side::Rust;
    }
    let root = args
        .iter()
        .position(|arg| arg == "--root")
        .and_then(|at| args.get(at + 1))
        .map_or_else(|| here.to_path_buf(), |root| here.join(PathBuf::from(root)));
    if root.join("crucible.md").is_file() || root.join("composer.json").is_file() {
        Side::Php
    } else if root.join("Cargo.toml").is_file() {
        Side::Rust
    } else {
        Side::Php
    }
}

/// Run the side the command line and its project name.
pub fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let here = std::env::current_dir().unwrap_or_default();
    match side(&args, &here) {
        Side::Php => crate::main(),
        Side::Rust => {
            crucible_rust::main();
            ExitCode::SUCCESS
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A project folder holding `files`, empty ones.
    fn project(test: &str, files: &[&str]) -> PathBuf {
        let root = std::env::temp_dir().join(format!("crucible-one-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("project");
        for file in files {
            std::fs::write(root.join(file), "").expect("file");
        }
        root
    }

    fn args(line: &[&str]) -> Vec<String> {
        line.iter().map(|arg| arg.to_string()).collect()
    }

    #[test]
    fn cargo_crucible_is_always_the_rust_side() {
        let php = project("always", &["crucible.md", "composer.json"]);
        assert_eq!(
            Side::Rust,
            side(&args(&["cargo-crucible", "crucible"]), &php)
        );
        assert_eq!(
            Side::Rust,
            side(&args(&["/bin/cargo-crucible", "crucible", "--list"]), &php)
        );
        let _ = std::fs::remove_dir_all(php);
    }

    #[test]
    fn the_bare_command_reads_the_project() {
        for (test, files, expected) in [
            ("declared", &["crucible.md", "Cargo.toml"][..], Side::Php),
            ("composer", &["composer.json", "Cargo.toml"][..], Side::Php),
            ("cargo", &["Cargo.toml"][..], Side::Rust),
            ("neither", &[][..], Side::Php),
        ] {
            let root = project(test, files);
            assert_eq!(expected, side(&args(&["cargo-crucible"]), &root), "{test}");
            assert_eq!(
                expected,
                side(&args(&["/bin/cargo-crucible", "--list"]), &root),
                "{test}"
            );
            let _ = std::fs::remove_dir_all(root);
        }
    }

    #[test]
    fn the_project_is_the_root_given() {
        let here = project("here", &["Cargo.toml"]);
        let php = project("there", &["crucible.md"]);
        let line = args(&["cargo-crucible", "--root", &php.to_string_lossy()]);
        assert_eq!(Side::Php, side(&line, &here));
        assert_eq!(
            Side::Rust,
            side(&args(&["cargo-crucible", "--jobs", "2"]), &here)
        );
        let _ = std::fs::remove_dir_all(here);
        let _ = std::fs::remove_dir_all(php);
    }
}
