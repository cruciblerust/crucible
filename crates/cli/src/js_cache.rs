//! The JavaScript side's per-file result cache. A standalone test file whose
//! reachable project modules, setup modules, configuration, frontmatter
//! context and Node/runtime inputs are byte-identical to a previous clean
//! run is not started again; its tests are reported `cached`.
//!
//! Markdown documents and files the import graph cannot follow (dynamic
//! imports, bundler-only aliases) are never cached: what they execute is not
//! something the graph can name. Only passes and skips (with at least one
//! pass) are stored.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::cache;
use crate::declared::Js;
use crate::js::{self, RunnerGroup};
use crate::result_cache::{self, CachedTest};

const DIR: &str = "js-file-results";

#[derive(Debug, Clone)]
struct Plan {
    prefix: String,
    deps: Vec<String>,
    fingerprint: String,
}

pub struct JsResultCache {
    root: PathBuf,
    dir: PathBuf,
    files: BTreeMap<String, Option<Plan>>,
}

impl JsResultCache {
    pub fn disabled(cache_dir: &Path) -> Self {
        Self {
            root: PathBuf::new(),
            dir: cache_dir.join(DIR),
            files: BTreeMap::new(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn prepare(
        root: &Path,
        cache_dir: &Path,
        declared: &Js,
        config_path: Option<&Path>,
        contexts: &BTreeMap<String, serde_json::Value>,
        groups: &[RunnerGroup],
        node_versions: &BTreeMap<String, String>,
        variation: &str,
        enabled: bool,
    ) -> Self {
        if !enabled {
            return Self::disabled(cache_dir);
        }
        let mut files: Vec<String> = contexts.keys().cloned().collect();
        // A `.crucible.md` test file is not self-contained: its JavaScript
        // fences import modules the Oxc graph cannot see. Keep it uncached.
        files.retain(|file| !file.ends_with(".crucible.md") && crucible_js::is_script(file));
        files.sort();
        files.dedup();
        if files.is_empty() {
            return Self::disabled(cache_dir);
        }

        let config = config_string(root, declared, config_path, groups, node_versions);
        let mut graph = crucible_js::graph::Graph::new(root);
        let mut setup_deps = Vec::new();
        let mut setup_blocked = false;
        for setup in &declared.test.setup_files {
            if !root.join(setup).is_file() {
                setup_blocked = true;
                break;
            }
            let (reached, opaque) = graph.reach(setup);
            setup_blocked |= opaque;
            setup_deps.extend(reached);
            setup_deps.push(setup.clone());
            if setup_blocked {
                break;
            }
        }
        setup_deps.sort();
        setup_deps.dedup();

        let mut hashes: BTreeMap<String, String> = BTreeMap::new();
        let mut planned = BTreeMap::new();
        for file in &files {
            if setup_blocked {
                planned.insert(file.clone(), None);
                continue;
            }
            let (reached, opaque) = graph.reach(file);
            if opaque {
                planned.insert(file.clone(), None);
                continue;
            }
            let context = contexts
                .get(file)
                .map(serde_json::to_string)
                .transpose()
                .ok()
                .flatten()
                .unwrap_or_default();
            let prefix = format!("{config}\0{context}\0{variation}");
            let mut deps: Vec<String> = reached.into_iter().collect();
            deps.extend(setup_deps.iter().cloned());
            deps.push(file.clone());
            deps.sort();
            deps.dedup();
            let entry = deps
                .iter()
                .all(|dep| root.join(dep).is_file())
                .then(|| fingerprint_for(root, &prefix, &deps, &mut hashes))
                .flatten()
                .map(|fingerprint| Plan {
                    prefix,
                    deps,
                    fingerprint,
                });
            planned.insert(file.clone(), entry);
        }
        Self {
            root: root.to_path_buf(),
            dir: cache_dir.join(DIR),
            files: planned,
        }
    }

    pub fn fingerprint(&self, file: &str) -> Option<String> {
        self.files
            .get(file)?
            .as_ref()
            .map(|plan| plan.fingerprint.clone())
    }

    /// The cached tests when this file's inputs are unchanged; None otherwise.
    pub fn hit(&self, file: &str) -> Option<Vec<CachedTest>> {
        let fingerprint = self.fingerprint(file)?;
        result_cache::load_valid_in(&self.dir, file, &fingerprint)
    }

    /// How many tests the filter left out of the stored run of `file`.
    pub fn left_out(&self, file: &str) -> u64 {
        result_cache::left_out_in(&self.dir, file)
    }

    /// Why a finished run of `file` was not stored, or None when it is.
    pub fn why_not_stored(
        &self,
        file: &str,
        code: Option<i32>,
        stderr: &str,
        tests: &[CachedTest],
    ) -> Option<&'static str> {
        let fingerprint = self.fingerprint(file);
        let unchanged = fingerprint
            .as_deref()
            .is_some_and(|fingerprint| self.unchanged(file, fingerprint));
        crate::not_stored(fingerprint.as_deref(), code, stderr, tests, unchanged)
    }

    fn unchanged(&self, file: &str, fingerprint: &str) -> bool {
        let Some(plan) = self.files.get(file).and_then(Option::as_ref) else {
            return false;
        };
        let mut hashes = BTreeMap::new();
        fingerprint_for(&self.root, &plan.prefix, &plan.deps, &mut hashes).as_deref()
            == Some(fingerprint)
    }

    /// Store a clean run of `file`, as PHP's result cache does: exit 0, no
    /// stderr, at least one pass, and every outcome pass or skip.
    pub fn save_clean(
        &self,
        file: &str,
        code: Option<i32>,
        stderr: &str,
        tests: Vec<CachedTest>,
        left_out: u64,
    ) {
        let Some(fingerprint) = self.fingerprint(file) else {
            return;
        };
        if code != Some(0)
            || !stderr.trim().is_empty()
            || tests.is_empty()
            || !tests.iter().any(|test| test.outcome == "pass")
            || !tests
                .iter()
                .all(|test| matches!(test.outcome.as_str(), "pass" | "skip"))
            || !self.unchanged(file, &fingerprint)
        {
            return;
        }
        let _ = result_cache::save_in(&self.dir, file, &fingerprint, tests, left_out);
    }

    /// Whether the cache plan knows `file` (so its events may be recorded).
    pub fn knows(&self, file: &str) -> bool {
        self.files.contains_key(file)
    }
}

fn fingerprint_for(
    root: &Path,
    prefix: &str,
    deps: &[String],
    hashes: &mut BTreeMap<String, String>,
) -> Option<String> {
    let mut bytes = prefix.as_bytes().to_vec();
    bytes.push(0);
    cache::append_dependency_hashes(root, deps, hashes, &mut bytes)?;
    Some(cache::sha256::hex(&bytes))
}

fn config_string(
    root: &Path,
    declared: &Js,
    config_path: Option<&Path>,
    groups: &[RunnerGroup],
    node_versions: &BTreeMap<String, String>,
) -> String {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(cache::WRITER.as_bytes());
    bytes.push(0);
    bytes.extend_from_slice(format!("{declared:?}").as_bytes());
    bytes.push(0);
    for (node, version) in node_versions {
        bytes.extend_from_slice(node.as_bytes());
        bytes.push(b'=');
        bytes.extend_from_slice(version.as_bytes());
        bytes.push(0);
    }
    let mut group_rows: Vec<(String, Option<String>, String)> = groups
        .iter()
        .map(|group| (group.name.clone(), group.script.clone(), group.node.clone()))
        .collect();
    group_rows.sort();
    for (name, script, node) in &group_rows {
        bytes.extend_from_slice(name.as_bytes());
        bytes.push(0);
        if let Some(script) = script {
            bytes.extend_from_slice(script.as_bytes());
            bytes.push(0);
            if let Ok(content) = fs::read(root.join(script)) {
                bytes.extend_from_slice(cache::sha256::hex(&content).as_bytes());
            }
        }
        bytes.push(0);
        bytes.extend_from_slice(node.as_bytes());
        bytes.push(0);
    }

    let mut paths = vec![
        root.join("crucible.md"),
        root.join("crucible.toml"),
        root.join("tests/crucible.toml"),
    ];
    if let Some(path) = config_path {
        paths.push(if path.is_absolute() {
            path.to_path_buf()
        } else {
            root.join(path)
        });
    }
    if let Some(vite) = declared.test.vite_config.as_deref()
        && !vite.is_empty()
    {
        paths.push(root.join(vite));
    }
    collect_config_files(root, root, &mut paths);
    paths.sort();
    paths.dedup();
    for path in paths {
        bytes.extend_from_slice(path.to_string_lossy().as_bytes());
        bytes.push(0);
        if let Ok(content) = fs::read(&path) {
            bytes.extend_from_slice(cache::sha256::hex(&content).as_bytes());
        }
        bytes.push(0);
    }
    cache::sha256::hex(&bytes)
}

/// The project files that configure JavaScript tests: package manifests,
/// lockfiles, Vite/Vitest/TypeScript configs and env files.
fn collect_config_files(root: &Path, dir: &Path, found: &mut Vec<PathBuf>) {
    for path in crate::paths::sorted_entries(dir) {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        if path.is_dir() {
            if name.starts_with('.')
                || matches!(
                    name.as_str(),
                    "node_modules" | "vendor" | "target" | "storage"
                )
            {
                continue;
            }
            collect_config_files(root, &path, found);
        } else if path.is_file() {
            let relative = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            if js::configures(&relative) {
                found.push(path);
            }
        }
    }
}
