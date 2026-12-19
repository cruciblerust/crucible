//! crucible's JavaScript runner, built into the binary.
//!
//! The JavaScript side's counterpart of `crucible-php`. The runner is
//! JavaScript: it has to run inside the project's own `node`, with the
//! project's own Vite when it has one, so a test reaches the project's
//! modules as the project builds them (TypeScript, a Vue single-file
//! component, an alias). Its files are part of this crate, so a crucible
//! binary carries the runner it was tested with. [`Runner::install`] writes
//! them, with the rules, to a folder of their own once per build, and
//! [`Runner::command`] starts one `node` on one test file. The runner writes
//! the file's events to stdout, one JSON line each, the PHP runner's stream:
//! `suite:start`, `test:start`, `test:output`, `test:finish`, `suite:finish`.
//!
//! A test file is written as for Vitest (`import { describe, it, expect }
//! from 'vitest'`); the runner answers that import with its own API, so no
//! Vitest is installed or started.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use crucible_rules::RULES_JSON;

pub mod coverage;
pub mod graph;
pub mod pool;

/// The flag that starts a runner as a worker: `PROTOCOL.md`.
pub const WORKER_FLAG: &str = "--crucible-worker";

/// The oldest Node the JavaScript side runs on, as its major and as said:
/// `module.registerHooks`, which maps `vitest` to the runner's API without
/// Vite, is in 22.15 and every 24.
pub const NODE_FLOOR: (u32, u32, &str) = (22, 15, "22.15");

/// Whether `node` is a Node the JavaScript side runs on: its version, or why not.
pub fn node_version(node: &str) -> Result<String, String> {
    let output = Command::new(node)
        .arg("--version")
        .output()
        .map_err(|e| format!("{node} did not start: {e}"))?;
    judge_version(node, String::from_utf8_lossy(&output.stdout).trim())
}

/// The verdict on what `node --version` said: `v<major>.<minor>.<patch>`.
pub fn judge_version(node: &str, said: &str) -> Result<String, String> {
    let version = said.strip_prefix('v').unwrap_or(said);
    let mut parts = version.split('.').map(str::parse::<u32>);
    let (Some(Ok(major)), Some(Ok(minor))) = (parts.next(), parts.next()) else {
        return Err(format!("{node} did not say its version: {said:?}"));
    };
    if (major, minor) < (NODE_FLOOR.0, NODE_FLOOR.1) {
        return Err(format!(
            "the JavaScript side runs on Node {} or newer, and {node} is Node {version}",
            NODE_FLOOR.2
        ));
    }
    Ok(version.to_owned())
}

/// Whether `path` is a module the JavaScript side loads, by its extension.
pub fn is_script(path: &str) -> bool {
    const EXTENSIONS: &[&str] = &[
        ".js", ".mjs", ".cjs", ".jsx", ".ts", ".mts", ".cts", ".tsx", ".vue", ".json",
    ];
    EXTENSIONS.iter().any(|ext| path.ends_with(ext))
}

/// Whether a file is a JavaScript test file by its name: `.test.` or
/// `.spec.` before a script extension, Vitest's own naming.
pub fn is_test_file(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return false;
    };
    ["js", "mjs", "cjs", "ts", "mts", "cts", "jsx", "tsx"].contains(&ext)
        && (stem.ends_with(".test") || stem.ends_with(".spec"))
}

macro_rules! runner_files {
    ($($path:literal),* $(,)?; $($other:expr),* $(,)?) => {
        &[$(($path, include_str!(concat!("../runner/", $path))),)* $($other,)*]
    };
}

const FILES: &[(&str, &str)] = runner_files![
    "runner.mjs",
    "api.mjs",
    "equals.mjs",
    "events.mjs",
    "coverage.mjs",
    "load.mjs";
    ("rules.json", RULES_JSON),
];

/// The runner as written to disk.
#[derive(Debug, Clone)]
pub struct Runner {
    dir: PathBuf,
}

impl Runner {
    /// Writes the runner into `base`, in a folder named by a fingerprint of
    /// its files, and returns it, as the PHP side's does: a folder already
    /// there is used as it is, and two writers each write their own and
    /// rename it into place.
    pub fn install(base: &Path) -> io::Result<Self> {
        let dir = base.join(format!("crucible-js-{:016x}", fingerprint()));
        if dir.join("runner.mjs").is_file() {
            return Ok(Self { dir });
        }
        static CALLS: AtomicU64 = AtomicU64::new(0);
        let partial = base.join(format!(
            "crucible-js-{:016x}.{}.{}",
            fingerprint(),
            std::process::id(),
            CALLS.fetch_add(1, Ordering::Relaxed)
        ));
        for (path, content) in FILES {
            let target = partial.join(path);
            fs::create_dir_all(target.parent().expect("a runner file has a folder"))?;
            fs::write(target, content)?;
        }
        if fs::rename(&partial, &dir).is_err() && dir.join("runner.mjs").is_file() {
            fs::remove_dir_all(&partial)?;
        }
        if dir.join("runner.mjs").is_file() {
            Ok(Self { dir })
        } else {
            Err(io::Error::other(format!(
                "the runner did not land in {}",
                dir.display()
            )))
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// `node` running `file`, a path relative to `root`, with `filter`, a
    /// `--filter` as the PHP side reads it, matched against each test's id.
    pub fn command(&self, node: &str, root: &Path, file: &str, filter: Option<&str>) -> Command {
        let mut command = Command::new(node);
        command
            .arg(self.dir.join("runner.mjs"))
            .arg(self.dir.join("rules.json"))
            .arg(root)
            .arg(file)
            .arg(filter.unwrap_or_default())
            .current_dir(root);
        command
    }

    /// The built-in runner as a worker on `root` (`PROTOCOL.md`): it reads
    /// one test file a line on stdin.
    pub fn worker(&self, node: &str, root: &Path, filter: Option<&str>) -> Command {
        self.external(node, &self.dir.join("runner.mjs"), root, filter)
    }

    /// Another runner that speaks the protocol, `runner` (a script `node`
    /// starts, so it needs no execute bit), as a worker on `root`: it is
    /// given the rules this crucible was built with.
    pub fn external(
        &self,
        node: &str,
        runner: &Path,
        root: &Path,
        filter: Option<&str>,
    ) -> Command {
        let mut command = Command::new(node);
        command
            .arg(runner)
            .arg(WORKER_FLAG)
            .arg(self.dir.join("rules.json"))
            .arg(root)
            .arg(filter.unwrap_or_default())
            .current_dir(root);
        command
    }
}

fn fingerprint() -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for (path, content) in FILES {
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
    fn a_test_file_is_named_as_for_vitest() {
        assert!(is_test_file("src/a.test.ts"));
        assert!(is_test_file("b.spec.mjs"));
        assert!(is_test_file("c/Counter.test.tsx"));
        assert!(!is_test_file("src/a.ts"));
        assert!(!is_test_file("testing.ts"));
        assert!(!is_test_file("a.test.md"));
    }

    #[test]
    fn a_node_below_the_floor_is_refused_by_name() {
        assert_eq!(judge_version("node", "v24.23.0"), Ok("24.23.0".to_owned()));
        assert_eq!(judge_version("node", "v22.15.0"), Ok("22.15.0".to_owned()));
        assert!(
            judge_version("node", "v22.14.0")
                .unwrap_err()
                .contains("22.15")
        );
        assert!(judge_version("node", "nonsense").is_err());
    }
}
