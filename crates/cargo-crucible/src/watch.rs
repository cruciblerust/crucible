use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use anyhow::Result;

use crate::command::run;

/// A cheap fingerprint of the files a run can observe: relative path, size
/// and modification time. Git-backed projects use the tracked and untracked
/// list; a non-git directory is walked, with `target/` and `.git/` skipped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    files: BTreeMap<PathBuf, (u64, u128)>,
}

pub fn snapshot(root: &Path) -> Result<Snapshot> {
    let mut files = BTreeMap::new();

    for path in files_in(root)? {
        let Ok(metadata) = fs::metadata(&path) else {
            continue;
        };

        if !metadata.is_file() {
            continue;
        }

        let relative = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);

        files.insert(relative, (metadata.len(), modified));
    }

    Ok(Snapshot { files })
}

/// A digest of the files a mutation run depends on (D-052): every `.rs` and
/// `.toml` file's relative path and content, and `Cargo.lock`'s. Generated
/// folders are left out as they are for the watch.
pub fn content_digest(root: &Path) -> Result<String> {
    let mut paths = files_in(root)?;
    paths.sort();

    let mut text = String::new();
    for path in paths {
        if !path.is_file() || !affects_mutants(&path) {
            continue;
        }
        let relative = path.strip_prefix(root).unwrap_or(&path);
        let content = fs::read(&path)?;
        text.push_str(&relative.to_string_lossy().replace('\\', "/"));
        text.push('\0');
        text.push_str(&crate::coverage_xml::sha1(&content));
        text.push('\n');
    }

    Ok(crate::coverage_xml::sha1(text.as_bytes()))
}

fn affects_mutants(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension == "rs" || extension == "toml")
        || path.file_name().is_some_and(|name| name == "Cargo.lock")
}

fn files_in(root: &Path) -> Result<Vec<PathBuf>> {
    let tracked = git_files(root, &["ls-files", "-z"]);
    let untracked = git_files(root, &["ls-files", "--others", "--exclude-standard", "-z"]);

    if let (Some(mut tracked), Some(untracked)) = (tracked, untracked) {
        tracked.extend(untracked);
        tracked.retain(|path| !ignored(root, path));
        return Ok(tracked);
    }

    let mut files = Vec::new();
    walk(root, root, &mut files)?;
    Ok(files)
}

fn git_files(root: &Path, args: &[&str]) -> Option<Vec<PathBuf>> {
    let args = args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>();
    let output = run(root, "git", &args).ok()?;

    if !output.success() {
        return None;
    }

    Some(
        output
            .stdout
            .split('\0')
            .filter(|name| !name.is_empty())
            .map(|name| root.join(name))
            .collect(),
    )
}

fn ignored(root: &Path, path: &Path) -> bool {
    let relative = path.strip_prefix(root).unwrap_or(path);

    relative.components().any(|component| {
        let component = component.as_os_str();
        component == "target" || component == ".git"
    })
}

fn walk(root: &Path, directory: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();

        if ignored(root, &path) {
            continue;
        }

        let metadata = entry.metadata()?;

        if metadata.is_dir() {
            walk(root, &path, files)?;
        } else if metadata.is_file() {
            files.push(path);
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::tempdir;

    use super::*;

    #[test]
    fn a_changed_source_file_changes_the_snapshot() {
        let directory = tempdir().expect("tempdir");
        let root = directory.path();

        fs::create_dir_all(root.join("src")).expect("src");
        fs::write(root.join("src/lib.rs"), "pub fn one() -> i32 { 1 }\n").expect("source");
        let first = snapshot(root).expect("first");

        fs::write(
            root.join("src/lib.rs"),
            "pub fn one() -> i32 { 2 } // changed\n",
        )
        .expect("change");
        let second = snapshot(root).expect("second");

        assert_ne!(first, second);
    }

    #[test]
    fn the_content_digest_follows_rust_and_cargo_files() {
        let directory = tempdir().expect("tempdir");
        let root = directory.path();

        crate::fixtures::files(
            root,
            &[
                ("src/lib.rs", "pub fn one() -> i32 { 1 }\n"),
                ("Cargo.toml", "[package]\nname = \"digest\"\n"),
                ("README.md", "readme\n"),
                ("target/generated.rs", "pub fn generated() {}\n"),
            ],
        );

        let first = content_digest(root).expect("first");
        fs::write(root.join("README.md"), "changed\n").expect("readme");
        fs::write(root.join("target/generated.rs"), "changed\n").expect("target");
        assert_eq!(first, content_digest(root).expect("same"));

        fs::write(root.join("src/lib.rs"), "pub fn one() -> i32 { 2 }\n").expect("source");
        assert_ne!(first, content_digest(root).expect("changed"));
    }

    #[test]
    fn target_is_not_part_of_the_watch() {
        let directory = tempdir().expect("tempdir");
        let root = directory.path();

        crate::fixtures::files(
            root,
            &[
                ("src/lib.rs", "pub fn one() -> i32 { 1 }\n"),
                ("target/build", "one"),
            ],
        );

        let first = snapshot(root).expect("first");
        fs::write(root.join("target/build"), "two").expect("change");
        let second = snapshot(root).expect("second");

        assert_eq!(first, second);
    }
}
