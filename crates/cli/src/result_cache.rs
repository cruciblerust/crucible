//! Per-file result cache: a file whose dependency closure (Graph + coverage
//! edges + scopes + config/bootstrap/environment/runner/PHP version) is
//! byte-identical to a previous all-pass run is not run again; its tests are
//! reported `cached`. Only passes/skips are ever stored; failures, risky,
//! flaky, coverage/observe/update-snapshots and frontmatter
//! `crucible.cache: false` are never cached. A run's filter/selection is part
//! of the fingerprint, so filtered/tagged runs reuse only their own entries;
//! a declared browser also hashes the project's frontend assets.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use crucible_php::Runner;
use serde_json::{Value, json};

use crate::cache;
use crate::declared::Declared;

const DIR: &str = "file-results";
pub(crate) const VERSION: u32 = 1;

#[derive(Debug, Clone)]
pub struct CachedTest {
    pub id: String,
    pub outcome: String,
    pub duration: f64,
}

#[derive(Debug, Clone)]
struct FileDeps {
    deps: Vec<String>,
    fingerprint: String,
}

/// The run's cache plan: per file either its dependency list or None when the
/// file cannot be cached (frontmatter `crucible.cache: false`, unreadable dependency).
pub struct ResultCache {
    root: PathBuf,
    dir: PathBuf,
    config: String,
    files: BTreeMap<String, Option<FileDeps>>,
}

impl ResultCache {
    pub fn disabled(cache_dir: &Path) -> Self {
        Self {
            root: PathBuf::new(),
            dir: cache_dir.join(DIR),
            config: String::new(),
            files: BTreeMap::new(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn prepare(
        root: &Path,
        cache_dir: &Path,
        runner: &Runner,
        php: &str,
        bootstrap: Option<&Path>,
        config_path: Option<&Path>,
        declared: &Declared,
        files: &[String],
        php_version: &str,
        variation: &str,
        enabled: bool,
    ) -> Self {
        if !enabled || files.is_empty() {
            return Self::disabled(cache_dir);
        }
        // A document that opted out pays no graph process at all.
        let eligible: Vec<String> = files
            .iter()
            .filter(|file| !cache_disabled(&root.join(file)))
            .cloned()
            .collect();
        if eligible.is_empty() {
            return Self::disabled(cache_dir);
        }
        let Some(closures) = graph_closures(runner, php, root, bootstrap, &eligible) else {
            return Self::disabled(cache_dir);
        };
        let coverage_edges = crate::select::coverage_edges(cache_dir);
        let config = format!(
            "{}\0{variation}",
            config_hash(root, config_path, bootstrap, declared, php_version)
        );
        // Each project file is read and hashed once for all test files.
        let mut hashes: BTreeMap<String, String> = BTreeMap::new();
        let mut planned = BTreeMap::new();
        for file in files {
            if !eligible.contains(file) {
                planned.insert(file.clone(), None);
                continue;
            }
            let mut deps: Vec<String> = closures.get(file).cloned().unwrap_or_default();
            deps.push(file.clone());
            if let Some(edge) = coverage_edges.get(file) {
                deps.extend(edge.iter().cloned());
            }
            deps.sort();
            deps.dedup();
            let files_ok = deps.iter().all(|dep| root.join(dep).is_file());
            let entry = files_ok
                .then(|| fingerprint_for(root, &config, file, &deps, &mut hashes))
                .flatten()
                .map(|fingerprint| FileDeps { deps, fingerprint });
            planned.insert(file.clone(), entry);
        }
        Self {
            root: root.to_path_buf(),
            dir: cache_dir.join(DIR),
            config,
            files: planned,
        }
    }

    /// The fingerprint computed when the cache plan was prepared, or None
    /// when the file is not cacheable.
    pub fn fingerprint(&self, file: &str) -> Option<String> {
        self.files
            .get(file)?
            .as_ref()
            .map(|entry| entry.fingerprint.clone())
    }

    /// Whether `file`'s inputs are still the same now, after its run.
    pub fn unchanged(&self, file: &str, fingerprint: &str) -> bool {
        let Some(entry) = self.files.get(file).and_then(Option::as_ref) else {
            return false;
        };
        let mut hashes = BTreeMap::new();
        fingerprint_for(&self.root, &self.config, file, &entry.deps, &mut hashes).as_deref()
            == Some(fingerprint)
    }

    /// A stored entry whose fingerprint matches and whose tests all passed or
    /// skipped (with at least one pass).
    pub fn load_valid(&self, file: &str, fingerprint: &str) -> Option<Vec<CachedTest>> {
        load_valid_in(&self.dir, file, fingerprint)
    }

    pub fn save(
        &self,
        file: &str,
        fingerprint: &str,
        tests: Vec<CachedTest>,
        left_out: u64,
    ) -> Result<(), String> {
        save_in(&self.dir, file, fingerprint, tests, left_out)
    }

    /// The tests a filter left out of the stored run of `file`.
    pub fn left_out(&self, file: &str) -> u64 {
        left_out_in(&self.dir, file)
    }
}

/// The file an entry for `file` is stored in, under `dir`.
fn entry_path(dir: &Path, file: &str) -> PathBuf {
    dir.join(format!("{}.json", cache::sha256::hex(file.as_bytes())))
}

/// A stored entry whose fingerprint matches and whose tests all passed or
/// skipped (with at least one pass).
pub(crate) fn load_valid_in(dir: &Path, file: &str, fingerprint: &str) -> Option<Vec<CachedTest>> {
    let text = fs::read_to_string(entry_path(dir, file)).ok()?;
    let stored: Value = serde_json::from_str(&text).ok()?;
    if stored["version"] != VERSION || stored["fingerprint"].as_str() != Some(fingerprint) {
        return None;
    }
    let tests: Vec<CachedTest> = stored["tests"]
        .as_array()?
        .iter()
        .filter_map(|test| {
            Some(CachedTest {
                id: test["id"].as_str()?.to_owned(),
                outcome: test["outcome"].as_str()?.to_owned(),
                duration: test["duration"].as_f64().unwrap_or(0.0),
            })
        })
        .collect();
    let has_pass = tests.iter().any(|test| test.outcome == "pass");
    let clean = tests
        .iter()
        .all(|test| matches!(test.outcome.as_str(), "pass" | "skip"));
    (has_pass && clean).then_some(tests)
}

/// How many tests the stored run of `file` left out by its filter.
pub(crate) fn left_out_in(dir: &Path, file: &str) -> u64 {
    fs::read_to_string(entry_path(dir, file))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|stored| stored["left_out"].as_u64())
        .unwrap_or(0)
}

/// Store a clean result for `file` under `dir`, atomically.
pub(crate) fn save_in(
    dir: &Path,
    file: &str,
    fingerprint: &str,
    tests: Vec<CachedTest>,
    left_out: u64,
) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let tests: Vec<Value> = tests
        .iter()
        .map(|test| {
            json!({
                "id": test.id,
                "outcome": test.outcome,
                "duration": test.duration,
            })
        })
        .collect();
    let stored = json!({
        "version": VERSION,
        "fingerprint": fingerprint,
        "tests": tests,
        "left_out": left_out,
    });
    let text = serde_json::to_string_pretty(&stored).map_err(|e| e.to_string())? + "\n";
    cache::replace(&entry_path(dir, file), &text)
}

fn graph_closures(
    runner: &Runner,
    php: &str,
    root: &Path,
    bootstrap: Option<&Path>,
    files: &[String],
) -> Option<BTreeMap<String, Vec<String>>> {
    let mut child = runner
        .graph(php, root, bootstrap)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    let asked = json!({ "tests": files });
    child
        .stdin
        .take()?
        .write_all(asked.to_string().as_bytes())
        .ok()?;
    let output = child.wait_with_output().ok()?;
    if !output.status.success() {
        return None;
    }
    let answer: Value = serde_json::from_slice(&output.stdout).ok()?;
    let closures = answer.get("closures")?.as_object()?;
    let mut map = BTreeMap::new();
    for (file, list) in closures {
        let deps: Vec<String> = list
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        map.insert(file.clone(), deps);
    }
    Some(map)
}

fn config_hash(
    root: &Path,
    config_path: Option<&Path>,
    bootstrap: Option<&Path>,
    declared: &Declared,
    php_version: &str,
) -> String {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(cache::WRITER.as_bytes());
    bytes.push(0);
    bytes.extend_from_slice(php_version.as_bytes());
    bytes.push(0);
    bytes.extend_from_slice(declared.to_string().as_bytes());
    bytes.push(0);
    for (name, value) in &declared.ini {
        bytes.extend_from_slice(name.as_bytes());
        bytes.push(b'=');
        bytes.extend_from_slice(value.as_bytes());
        bytes.push(0);
    }
    let mut paths: Vec<PathBuf> = vec![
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
    if let Some(path) = bootstrap {
        paths.push(path.to_path_buf());
    }
    for file in &declared.environment {
        paths.push(root.join(file));
    }
    for path in paths {
        bytes.extend_from_slice(path.to_string_lossy().as_bytes());
        bytes.push(0);
        if let Ok(content) = fs::read(&path) {
            bytes.extend_from_slice(cache::sha256::hex(&content).as_bytes());
        }
        bytes.push(0);
    }
    // The class graph cannot see functions, `require`d files or framework
    // helpers, so a cached pass must also depend on the project's PHP tree:
    // any PHP source change invalidates cached files instead of risking a
    // false green. A declared browser also reads the frontend sources and
    // stylesheets its pages load.
    bytes.extend_from_slice(
        cache::sha256::hex(
            project_php(root, &declared.source, declared.browser.is_some()).as_bytes(),
        )
        .as_bytes(),
    );
    bytes.push(0);
    cache::sha256::hex(&bytes)
}

pub(crate) fn project_php(root: &Path, sources: &[String], browser: bool) -> String {
    fn walk(root: &Path, dir: &Path, sources: &[String], browser: bool, found: &mut Vec<String>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if path.is_dir() {
                if name.starts_with('.')
                    || matches!(
                        name.as_str(),
                        "vendor" | "node_modules" | "target" | "storage"
                    )
                {
                    continue;
                }
                walk(root, &path, sources, browser, found);
            } else if path.is_file() {
                let relative = slashed(root, &path);
                let in_source = sources.iter().any(|source| {
                    let prefix = source.trim_end_matches('/');
                    relative == prefix
                        || relative
                            .strip_prefix(prefix)
                            .is_some_and(|rest| rest.starts_with('/'))
                });
                let extension = path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                let under_tests = relative.starts_with("tests/")
                    || relative.starts_with("test/")
                    || relative.starts_with("spec/");
                let data = matches!(
                    extension.as_str(),
                    "php"
                        | "inc"
                        | "phtml"
                        | "json"
                        | "yaml"
                        | "yml"
                        | "xml"
                        | "ini"
                        | "env"
                        | "sql"
                        | "csv"
                        | "txt"
                );
                let frontend = browser
                    && matches!(
                        extension.as_str(),
                        "js" | "mjs"
                            | "cjs"
                            | "jsx"
                            | "ts"
                            | "tsx"
                            | "vue"
                            | "svelte"
                            | "html"
                            | "css"
                            | "scss"
                            | "sass"
                            | "less"
                            | "svg"
                            | "png"
                            | "jpg"
                            | "jpeg"
                            | "gif"
                            | "webp"
                            | "ico"
                            | "woff"
                            | "woff2"
                    );
                if in_source || under_tests || data || frontend {
                    found.push(relative);
                }
            }
        }
    }
    fn slashed(root: &Path, path: &Path) -> String {
        path.strip_prefix(root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/")
    }
    let mut files = Vec::new();
    walk(root, root, sources, browser, &mut files);
    files.sort();
    files.dedup();
    let mut text = String::new();
    for file in files {
        text.push_str(&file);
        text.push('\0');
        if let Ok(content) = fs::read(root.join(&file)) {
            text.push_str(&cache::sha256::hex(&content));
        }
        text.push('\n');
    }
    text
}

fn fingerprint_for(
    root: &Path,
    config: &str,
    file: &str,
    deps: &[String],
    hashes: &mut BTreeMap<String, String>,
) -> Option<String> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(config.as_bytes());
    bytes.push(0);
    bytes.extend_from_slice(file.as_bytes());
    bytes.push(0);
    cache::append_dependency_hashes(root, deps, hashes, &mut bytes)?;
    Some(cache::sha256::hex(&bytes))
}

/// Whether a document's frontmatter declares `crucible.cache: false`.
pub(crate) fn cache_disabled(path: &Path) -> bool {
    let Ok(text) = fs::read_to_string(path) else {
        return true;
    };
    match crucible_rules::frontmatter::frontmatter_values(&text) {
        Ok(Some(values)) => matches!(values.get("cache"), Some(serde_json::Value::Bool(false))),
        Ok(None) => false,
        Err(_) => true,
    }
}
