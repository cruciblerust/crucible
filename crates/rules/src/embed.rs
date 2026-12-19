//! Embedded runner files, written to disk once per build.
//!
//! The PHP and JavaScript runner crates both carry their runner's files as
//! `include_str!` pairs and must write them where the project's interpreter can
//! start them. The folder's name is a fingerprint of every path and byte, so a
//! new build never runs an old runner; two writers at once each build a folder
//! of their own and rename it into place, and the loser keeps the winner's.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Embeds a runner's `runner/` files as `(relative path, content)` pairs,
/// followed by any `(path, content)` pairs given after the semicolon.
#[macro_export]
macro_rules! runner_files {
    ($($path:literal),* $(,)?; $($other:expr),* $(,)?) => {
        &[$(($path, include_str!(concat!("../runner/", $path))),)* $($other,)*]
    };
}

/// Declares a crate's `Runner` over an [`Embedded`] folder: its install and
/// directory access, common to the PHP and JavaScript runners.
#[macro_export]
macro_rules! runner_handle {
    ($name:literal, $entry:literal, $files:expr) => {
        /// The runner as written to disk.
        #[derive(Debug, Clone)]
        pub struct Runner($crate::embed::Embedded);

        impl Runner {
            /// Writes the runner into `base`, in a folder named by a
            /// fingerprint of its files, and returns it; a folder already there
            /// is used as it is.
            pub fn install(base: &::std::path::Path) -> ::std::io::Result<Self> {
                let embedded = $crate::embed::Embedded::install(base, $name, $entry, $files)?;
                Ok(Self(embedded))
            }

            pub fn dir(&self) -> &::std::path::Path {
                self.0.dir()
            }
        }
    };
}

/// A runner's folder on disk, named by a fingerprint of its files.
#[derive(Debug, Clone)]
pub struct Embedded {
    dir: PathBuf,
}

impl Embedded {
    /// Writes `files` as `base/<name>-<fingerprint>/<path>` and returns it,
    /// reusing the folder when `entry` is already there.
    pub fn install(
        base: &Path,
        name: &str,
        entry: &str,
        files: &[(&str, &str)],
    ) -> io::Result<Self> {
        let hash = fingerprint(files);
        let dir = base.join(format!("{name}-{hash:016x}"));
        if !dir.join(entry).is_file() {
            // Named by process and by call, so no two writers share one.
            static CALLS: AtomicU64 = AtomicU64::new(0);
            let partial = base.join(format!(
                "{name}-{hash:016x}.{}.{}",
                std::process::id(),
                CALLS.fetch_add(1, Ordering::Relaxed)
            ));
            for (path, content) in files {
                let target = partial.join(path);
                fs::create_dir_all(target.parent().expect("a runner file has a folder"))?;
                fs::write(target, content)?;
            }
            if fs::rename(&partial, &dir).is_err() && dir.join(entry).is_file() {
                fs::remove_dir_all(&partial)?;
            }
            if !dir.join(entry).is_file() {
                return Err(io::Error::other(format!(
                    "the runner did not land in {}",
                    dir.display()
                )));
            }
        }
        Ok(Self { dir })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn file(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }
}

/// FNV-1a over every path and its bytes: changes whenever any file does.
fn fingerprint(files: &[(&str, &str)]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for (path, content) in files {
        for byte in path.bytes().chain([0]).chain(content.bytes()).chain([0]) {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_writes_once_and_changes_with_the_content() {
        let base = std::env::temp_dir().join(format!("crucible-embed-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let first = [("runner.js", "one"), ("rules.json", "{}")];
        let dir = Embedded::install(&base, "demo", "runner.js", &first).unwrap();
        assert_eq!(fs::read_to_string(dir.file("runner.js")).unwrap(), "one");
        let again = Embedded::install(&base, "demo", "runner.js", &first).unwrap();
        assert_eq!(dir.dir(), again.dir());
        let second = [("runner.js", "two"), ("rules.json", "{}")];
        let fresh = Embedded::install(&base, "demo", "runner.js", &second).unwrap();
        assert_ne!(dir.dir(), fresh.dir());
        assert_eq!(fs::read_to_string(fresh.file("runner.js")).unwrap(), "two");
        let _ = fs::remove_dir_all(&base);
    }
}
