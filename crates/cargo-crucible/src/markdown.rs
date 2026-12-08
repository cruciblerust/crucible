//! `.crucible.md` test files (D-043): found by their suffix, run by rustdoc
//! with the crates Cargo gives the package's own doctests.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::runner::TestOptions;

/// The suffix that makes a Markdown file a test file.
pub const SUFFIX: &str = ".crucible.md";

/// What rustdoc needs to compile a package's Markdown tests.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Crates {
    pub edition: String,
    /// `--extern name=path`: the package's library, its dependencies and dev-dependencies.
    pub externs: Vec<(String, PathBuf)>,
    /// `-L dependency=dir`: where every library of the build sits, for transitive crates.
    pub search: Vec<PathBuf>,
}

/// The `.crucible.md` files under `directory`, sorted. `target`, hidden
/// directories and a nested package's directory are not descended.
pub fn files(directory: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut directories = vec![directory.to_path_buf()];

    while let Some(current) = directories.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };

        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            let name = name.to_string_lossy();

            if path.is_dir() {
                let skipped =
                    name == "target" || name.starts_with('.') || path.join("Cargo.toml").is_file();
                if !skipped {
                    directories.push(path);
                }
            } else if name.ends_with(SUFFIX) {
                found.push(path);
            }
        }
    }

    found.sort();
    found
}

/// Each package's crates, by its manifest directory, from `cargo metadata`
/// and the `compiler-artifact` lines of a `cargo test --no-run` build.
pub fn crates(metadata: &str, build: &str) -> BTreeMap<PathBuf, Crates> {
    use cargo_metadata::{DependencyKind, Message, Metadata};

    let Ok(metadata) = serde_json::from_str::<Metadata>(metadata) else {
        return BTreeMap::new();
    };

    // Each package's library file: an `.rlib`, or the shared object of a
    // proc-macro; a test executable is not a library.
    let mut libraries = BTreeMap::new();
    for message in Message::parse_stream(build.as_bytes()).flatten() {
        let Message::CompilerArtifact(artifact) = message else {
            continue;
        };
        if artifact.executable.is_some() || artifact.profile.test {
            continue;
        }
        let library = artifact
            .filenames
            .iter()
            .find(|file| matches!(file.extension(), Some("rlib" | "so" | "dylib" | "dll")));
        if let Some(library) = library {
            libraries
                .entry(artifact.package_id.repr.clone())
                .or_insert_with(|| library.as_std_path().to_path_buf());
        }
    }

    let mut search = libraries
        .values()
        .filter_map(|library| library.parent().map(Path::to_path_buf))
        .collect::<Vec<_>>();
    search.sort();
    search.dedup();

    let nodes = metadata
        .resolve
        .as_ref()
        .map(|resolve| resolve.nodes.as_slice())
        .unwrap_or_default();
    let mut by_directory = BTreeMap::new();

    for package in metadata.workspace_packages() {
        let Some(directory) = package.manifest_path.parent() else {
            continue;
        };
        let mut externs = Vec::new();

        let own = package
            .targets
            .iter()
            .find(|target| target.is_lib() || target.is_proc_macro());
        if let (Some(target), Some(library)) = (own, libraries.get(&package.id.repr)) {
            externs.push((target.name.replace('-', "_"), library.clone()));
        }

        if let Some(node) = nodes.iter().find(|node| node.id == package.id) {
            for dependency in &node.deps {
                let used = dependency.dep_kinds.iter().any(|kind| {
                    matches!(
                        kind.kind,
                        DependencyKind::Normal | DependencyKind::Development
                    )
                });
                if used && let Some(library) = libraries.get(&dependency.pkg.repr) {
                    externs.push((dependency.name.clone(), library.clone()));
                }
            }
        }

        externs.sort();
        externs.dedup();
        by_directory.insert(
            directory.as_std_path().to_path_buf(),
            Crates {
                edition: package.edition.as_str().to_string(),
                externs,
                search: search.clone(),
            },
        );
    }

    by_directory
}

/// `rustdoc --test` for one file, with the run's filter, exclusions and threads.
pub fn rustdoc_args(
    file: &Path,
    package: &Path,
    crates: &Crates,
    options: TestOptions<'_>,
) -> Vec<String> {
    let mut args = vec![
        "--test".to_string(),
        file.display().to_string(),
        "--test-run-directory".to_string(),
        package.display().to_string(),
        "--edition".to_string(),
        crates.edition.clone(),
    ];

    for directory in &crates.search {
        args.push("-L".to_string());
        args.push(format!("dependency={}", directory.display()));
    }

    for (name, library) in &crates.externs {
        args.push("--extern".to_string());
        args.push(format!("{name}={}", library.display()));
    }

    // rustdoc splits each test argument on whitespace. A filter with a space
    // becomes several, any of which selects: more runs, never less. An
    // exclusion with a space would leave a word behind as a filter and run
    // less, so it is not passed and the test runs.
    let mut test_args = Vec::new();
    test_args.extend(options.filter.map(str::to_string));
    for name in options.skip {
        if !name.chars().any(char::is_whitespace) {
            test_args.push("--skip".to_string());
            test_args.push(name.clone());
        }
    }
    if let Some(threads) = options.test_threads {
        test_args.push(format!("--test-threads={threads}"));
    }

    for arg in test_args {
        args.push("--test-args".to_string());
        args.push(arg);
    }

    args
}

#[cfg(test)]
mod tests {
    use super::*;

    const METADATA: &str = include_str!("../tests/fixtures/markdown/metadata.json");
    const BUILD: &str = include_str!("../tests/fixtures/markdown/build.jsonl");

    fn names(crates: &Crates) -> Vec<&str> {
        crates
            .externs
            .iter()
            .map(|(name, _)| name.as_str())
            .collect()
    }

    #[test]
    fn a_test_file_is_found_by_its_suffix() {
        let root = tempfile::tempdir().expect("tempdir");
        let root = root.path();
        for (path, text) in [
            ("tests/orders.crucible.md", "# Orders\n"),
            ("docs/deep/cart.crucible.md", "# Cart\n"),
            ("tests/notes.md", "# Notes\n"),
            ("target/debug/copy.crucible.md", "# Built\n"),
            (".hidden/secret.crucible.md", "# Hidden\n"),
            ("member/Cargo.toml", "[package]\n"),
            ("member/tests/theirs.crucible.md", "# Theirs\n"),
        ] {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
            std::fs::write(path, text).expect("write");
        }

        assert_eq!(
            vec![
                root.join("docs/deep/cart.crucible.md"),
                root.join("tests/orders.crucible.md"),
            ],
            files(root)
        );
    }

    #[test]
    fn a_package_gets_its_library_dependencies_and_dev_dependencies() {
        let crates = crates(METADATA, BUILD);

        let app = &crates[Path::new("/work/ws/app")];
        assert_eq!(vec!["app", "devhelp", "helper"], names(app));
        assert_eq!("2024", app.edition);
        assert!(
            app.externs.iter().all(|(_, path)| {
                path.extension()
                    .is_some_and(|extension| extension == "rlib")
            }),
            "{app:?}"
        );
        assert!(
            app.externs[0].1.ends_with("libapp-ea48bb25df81dabd.rlib"),
            "{app:?}"
        );

        assert_eq!(vec!["helper"], names(&crates[Path::new("/work/ws/helper")]));
        assert!(names(&crates[Path::new("/work/ws/binonly")]).is_empty());
        assert_eq!(3, app.search.len(), "{app:?}");
    }

    #[test]
    fn rustdoc_gets_the_file_the_crates_and_the_runs_options() {
        let crates = Crates {
            edition: "2024".to_string(),
            externs: vec![("app".to_string(), PathBuf::from("/t/libapp.rlib"))],
            search: vec![PathBuf::from("/t")],
        };
        let skip = ["slow".to_string(), "two words".to_string()];
        let args = rustdoc_args(
            Path::new("app/tests/orders.crucible.md"),
            Path::new("app"),
            &crates,
            TestOptions {
                filter: Some("5)"),
                skip: &skip,
                test_threads: Some(1),
                ..TestOptions::default()
            },
        );

        assert_eq!(
            vec![
                "--test",
                "app/tests/orders.crucible.md",
                "--test-run-directory",
                "app",
                "--edition",
                "2024",
                "-L",
                "dependency=/t",
                "--extern",
                "app=/t/libapp.rlib",
                "--test-args",
                "5)",
                "--test-args",
                "--skip",
                "--test-args",
                "slow",
                "--test-args",
                "--test-threads=1",
            ],
            args
        );
    }
}
