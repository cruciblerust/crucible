use std::path::{Path, PathBuf};

use anyhow::Result;
use cargo_metadata::MetadataCommand;

use crate::command::run;

/// Files changed since `HEAD`, staged or not, plus untracked files.
///
/// A missing git, or a directory that is not a repository, is not an error:
/// the caller runs everything.
#[cfg(test)]
pub fn changed_files(root: &Path) -> Result<Vec<String>> {
    changed_files_since(root, "HEAD")
}

/// Files changed since `reference`, staged or not, plus untracked files.
///
/// `git diff <reference>` compares the working tree with the reference, so a
/// committed change since the reference is included as well. An unavailable
/// git or an unknown reference still runs everything, never nothing.
pub fn changed_files_since(root: &Path, reference: &str) -> Result<Vec<String>> {
    let mut files = Vec::new();

    for args in [
        // `--relative`: named from the workspace root, as `ls-files` names
        // untracked files, and a change outside the workspace left out.
        vec!["diff", "--name-only", "--relative", "-z", reference],
        vec!["ls-files", "--others", "--exclude-standard", "-z"],
    ] {
        let args = args.into_iter().map(str::to_string).collect::<Vec<_>>();

        let Ok(output) = run(root, "git", &args) else {
            return Ok(files);
        };

        if !output.success() {
            return Ok(files);
        }

        for name in output.stdout.split('\0').filter(|name| !name.is_empty()) {
            if name.starts_with("target/") || name.contains("/target/") {
                continue;
            }

            files.push(name.to_string());
        }
    }

    files.sort();
    files.dedup();

    Ok(files)
}

/// The change since `reference` as one unified diff: tracked files from
/// `git diff`, then each untracked file as a new one (D-035).
pub fn changed_diff(root: &Path, reference: &str) -> Result<String> {
    // The user's git config must not change what cargo-mutants reads.
    let plain = [
        "--no-color",
        "--no-ext-diff",
        "--src-prefix=a/",
        "--dst-prefix=b/",
    ];
    let git = |args: Vec<&str>| {
        let args = args.into_iter().map(str::to_string).collect::<Vec<_>>();
        run(root, "git", &args)
    };

    // `--relative`: paths from the workspace root, as the new files' are.
    let tracked = git([vec!["diff", "--relative"], plain.to_vec(), vec![reference]].concat())?;
    anyhow::ensure!(tracked.success(), "git diff {reference} failed");
    let mut diff = tracked.stdout;

    let untracked = git(vec!["ls-files", "--others", "--exclude-standard", "-z"])?;
    anyhow::ensure!(untracked.success(), "git ls-files failed");

    for file in untracked.stdout.split('\0').filter(|file| !file.is_empty()) {
        if file.starts_with("target/") || file.contains("/target/") {
            continue;
        }

        // `--no-index` exits 1 when the files differ, which a new file always does.
        let new = git([
            vec!["diff", "--no-index"],
            plain.to_vec(),
            vec!["/dev/null", file],
        ]
        .concat())?;
        diff.push_str(&new.stdout);
    }

    Ok(diff)
}

/// Each workspace package's canonical directory and name.
pub fn package_directories(root: &Path) -> Result<Vec<(PathBuf, String)>> {
    let metadata = MetadataCommand::new().current_dir(root).no_deps().exec()?;

    Ok(metadata
        .packages
        .into_iter()
        .filter_map(|package| {
            let directory = package.manifest_path.parent()?.as_std_path().to_path_buf();
            let directory = directory.canonicalize().unwrap_or(directory);
            Some((directory, package.name.to_string()))
        })
        .collect())
}

/// The Cargo packages whose directories contain a changed file.
///
/// A change outside every package — the workspace manifest, the lockfile —
/// returns none, and the caller runs the whole workspace.
pub fn packages_for(root: &Path, files: &[String]) -> Result<Vec<String>> {
    if files.is_empty() {
        return Ok(Vec::new());
    }

    // macOS' tempdir is a symlink (/var -> /private/var), and cargo metadata
    // reports the canonical path. Compare canonical paths so a file and its
    // package cannot appear to live in different trees.
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let metadata = MetadataCommand::new()
        .current_dir(root.clone())
        .no_deps()
        .exec()?;

    let mut packages = Vec::new();

    for package in metadata.packages {
        let Some(directory) = package.manifest_path.parent() else {
            continue;
        };

        let directory = directory
            .as_std_path()
            .canonicalize()
            .unwrap_or_else(|_| directory.as_std_path().to_path_buf());

        if files.iter().any(|file| {
            let path = root.join(file);
            let path = path.canonicalize().unwrap_or(path);
            path.starts_with(&directory)
        }) {
            packages.push(package.name.to_string());
        }
    }

    packages.sort();
    packages.dedup();

    Ok(packages)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::process::Command;

    use tempfile::tempdir;

    use super::*;

    /// A package named `fixture` at `root`, with a `src` folder.
    fn package(root: &Path) {
        fs::create_dir_all(root.join("src")).expect("src");
        fs::write(
            root.join("Cargo.toml"),
            "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )
        .expect("manifest");
    }

    /// A repository at `root` with everything in it committed.
    fn commit_all(root: &Path) {
        git(root, &["init", "-q"]);
        git(root, &["add", "-A"]);
        git(root, &["commit", "-qm", "fixture"]);
    }

    fn git(root: &Path, args: &[&str]) {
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

    #[test]
    fn a_changed_file_selects_its_package() {
        let directory = tempdir().expect("tempdir");
        let root = directory.path();

        package(root);
        fs::write(root.join("src/lib.rs"), "pub fn one() -> i32 { 1 }\n").expect("source");

        commit_all(root);

        fs::write(root.join("src/lib.rs"), "pub fn one() -> i32 { 2 }\n").expect("change");

        let files = changed_files(root).expect("changed files");
        assert_eq!(vec!["src/lib.rs".to_string()], files);

        let packages = packages_for(root, &files).expect("packages");
        assert_eq!(vec!["fixture".to_string()], packages);
    }

    #[test]
    fn a_workspace_below_the_repository_root_names_files_from_its_own_root() {
        let directory = tempdir().expect("tempdir");
        let top = directory.path();
        let root = top.join("app");

        package(&root);
        fs::write(root.join("src/lib.rs"), "pub fn one() -> i32 { 1 }\n").expect("lib");
        fs::write(top.join("README.md"), "# Top\n").expect("readme");

        commit_all(top);

        fs::write(root.join("src/lib.rs"), "pub fn one() -> i32 { 2 }\n").expect("change");
        fs::write(root.join("src/new.rs"), "pub fn two() -> i32 { 2 }\n").expect("new");
        fs::write(top.join("README.md"), "# Changed\n").expect("outside");

        let files = changed_files(&root).expect("changed files");

        assert_eq!(
            vec!["src/lib.rs".to_string(), "src/new.rs".to_string()],
            files
        );
        assert_eq!(
            vec!["fixture".to_string()],
            packages_for(&root, &files).expect("packages")
        );

        let diff = changed_diff(&root, "HEAD").expect("diff");
        assert!(diff.contains("+++ b/src/lib.rs"), "{diff}");
        assert!(diff.contains("+++ b/src/new.rs"), "{diff}");
        assert!(!diff.contains("README.md"), "{diff}");
    }

    #[test]
    fn a_ref_selects_the_working_tree_and_commits_since_it() {
        let directory = tempdir().expect("tempdir");
        let root = directory.path();

        fs::create_dir_all(root.join("src")).expect("src");
        fs::create_dir_all(root.join("tests")).expect("tests");
        fs::write(
            root.join("Cargo.toml"),
            "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )
        .expect("manifest");
        fs::write(root.join("src/lib.rs"), "pub fn one() -> i32 { 1 }\n").expect("lib");

        commit_all(root);

        fs::write(
            root.join("tests/two.rs"),
            "#[test]\nfn two() { assert_eq!(2, 1 + 1); }\n",
        )
        .expect("two");
        git(root, &["add", "-A"]);
        git(root, &["commit", "-qm", "two"]);

        fs::write(root.join("src/lib.rs"), "pub fn one() -> i32 { 3 }\n").expect("change");

        let working = changed_files(root).expect("working tree");
        assert_eq!(vec!["src/lib.rs".to_string()], working);

        let since = changed_files_since(root, "HEAD~1").expect("since ref");
        assert_eq!(
            vec!["src/lib.rs".to_string(), "tests/two.rs".to_string()],
            since
        );
        assert_eq!(
            vec!["fixture".to_string()],
            packages_for(root, &since).expect("packages")
        );
    }

    #[test]
    fn a_workspace_file_selects_no_package() {
        let directory = tempdir().expect("tempdir");
        let root = directory.path();

        fs::create_dir_all(root.join("crates/foo/src")).expect("member");
        fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nmembers = [\"crates/foo\"]\nresolver = \"3\"\n",
        )
        .expect("workspace");
        fs::write(
            root.join("crates/foo/Cargo.toml"),
            "[package]\nname = \"foo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )
        .expect("manifest");
        fs::write(
            root.join("crates/foo/src/lib.rs"),
            "pub fn one() -> i32 { 1 }\n",
        )
        .expect("source");

        commit_all(root);

        fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nmembers = [\"crates/foo\"]\nresolver = \"3\"\n# changed\n",
        )
        .expect("change");

        let files = changed_files(root).expect("changed files");
        let packages = packages_for(root, &files).expect("packages");

        assert_eq!(vec!["Cargo.toml".to_string()], files);
        assert!(packages.is_empty());
    }

    #[test]
    fn the_changed_diff_holds_tracked_edits_and_untracked_files() {
        let directory = tempdir().expect("tempdir");
        let root = directory.path();
        fs::create_dir_all(root.join("src")).expect("src");
        fs::write(root.join("src/lib.rs"), "pub fn one() -> i32 { 1 }\n").expect("lib");
        fs::write(root.join(".gitignore"), "target/\n").expect("ignore");
        commit_all(root);

        fs::write(root.join("src/lib.rs"), "pub fn one() -> i32 { 2 }\n").expect("edit");
        fs::write(root.join("src/new.rs"), "pub fn two() -> i32 { 2 }\n").expect("new");
        fs::create_dir_all(root.join("target")).expect("target");
        fs::write(root.join("target/out.rs"), "ignored\n").expect("build output");

        let diff = changed_diff(root, "HEAD").expect("diff");

        assert!(diff.contains("+++ b/src/lib.rs"), "{diff}");
        assert!(diff.contains("+pub fn one() -> i32 { 2 }"), "{diff}");
        assert!(diff.contains("--- /dev/null\n+++ b/src/new.rs"), "{diff}");
        assert!(!diff.contains("target/"), "{diff}");

        git(root, &["add", "-A"]);
        git(root, &["commit", "-qm", "two"]);
        assert_eq!("", changed_diff(root, "HEAD").expect("no change"));
    }
}
