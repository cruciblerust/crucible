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

use std::path::Path;
use std::process::Command;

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

/// Whether a Markdown document holds a `js` or `ts` code fence.
pub fn markdown_has_script(text: &str) -> bool {
    let mut fence: Option<(char, usize, bool)> = None;
    for line in text.lines() {
        if let Some((ch, len, script)) = fence {
            let trimmed = line.trim_start_matches(' ');
            let indent = line.len() - trimmed.len();
            let run = trimmed.chars().take_while(|c| *c == ch).count();
            if indent <= 3 && run >= len && trimmed[run..].trim().is_empty() {
                fence = None;
            } else if script {
                return true;
            }
            continue;
        }
        let trimmed = line.trim_start_matches(' ');
        let indent = line.len() - trimmed.len();
        if indent > 3 {
            continue;
        }
        let Some(first) = trimmed.chars().next() else {
            continue;
        };
        if first != '`' && first != '~' {
            continue;
        }
        let run = trimmed.chars().take_while(|c| *c == first).count();
        if run < 3 {
            continue;
        }
        let info = &trimmed[run..];
        if first == '`' && info.contains('`') {
            continue;
        }
        let language = info
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if language == "js" || language == "ts" {
            return true;
        }
        fence = Some((first, run, false));
    }
    false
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

const FILES: &[(&str, &str)] = crucible_rules::runner_files![
    "runner.mjs",
    "api.mjs",
    "equals.mjs",
    "events.mjs",
    "coverage.mjs",
    "load.mjs",
    "markdown.mjs",
    "vi.mjs",
    ;
    ("rules.json", RULES_JSON),
];

crucible_rules::runner_handle!("crucible-js", "runner.mjs", FILES);

impl Runner {
    /// `node` running `file`, a path relative to `root`, with `filter`, a
    /// `--filter` as the PHP side reads it, matched against each test's id.
    pub fn command(&self, node: &str, root: &Path, file: &str, filter: Option<&str>) -> Command {
        let mut command = Command::new(node);
        command
            .arg(self.0.file("runner.mjs"))
            .arg(self.0.file("rules.json"))
            .arg(root)
            .arg(file)
            .arg(filter.unwrap_or_default())
            .current_dir(root);
        command
    }

    /// The built-in runner as a worker on `root` (`PROTOCOL.md`): it reads
    /// one test file a line on stdin.
    pub fn worker(&self, node: &str, root: &Path, filter: Option<&str>) -> Command {
        self.external(node, &self.0.file("runner.mjs"), root, filter)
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
            .arg(self.0.file("rules.json"))
            .arg(root)
            .arg(filter.unwrap_or_default())
            .current_dir(root);
        command
    }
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
