//! `--coverage`: the lines each test ran, as Crucible collects them (its
//! MANUAL, "Coverage"; DESIGN D-041; `spec/cache-formats.md`).
//!
//! Each runner writes an artifact of its own (`runner/src/Coverage.php`) into
//! `coverage.tmp` under the cache; the run then merges them. A runner that
//! leaves none fails the run: a fraction of the suite is never judged as the
//! whole. The merge is written as the cache formats Crucible publishes:
//! `coverage-lines.json` (version 2), replaced, and `coverage-map.json`
//! (version 2), the test files' edges unioned into what earlier runs saw,
//! since a filtered run executes less and must not shrink the map.
//!
//! The report lists each source file under 100% with the lines no test ran,
//! then each declared target, then the total. A score is floored at two
//! places, never rounded up. A target under its floor fails the run. A source
//! file no test loaded has no lines the driver reported, so it is named, not
//! counted.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Map, Value, json};

use crate::declared::Declared;

/// The PHP settings that load a coverage driver for `php`: none when it
/// loads one already; else coverage mode for an Xdebug its php.ini loads in
/// another mode (`develop`, `debug`); else Xdebug in coverage mode, else
/// pcov, each asked by its bare name as php finds it in its extension folder.
pub fn driver(php: &str) -> Result<Vec<(String, String)>, String> {
    let candidates: [&[(&str, &str)]; 4] = [
        &[],
        &[("xdebug.mode", "coverage")],
        &[("zend_extension", "xdebug"), ("xdebug.mode", "coverage")],
        &[("extension", "pcov"), ("pcov.enabled", "1")],
    ];
    for settings in candidates {
        let mut probe = Command::new(php);
        for (name, value) in settings {
            probe.arg("-d").arg(format!("{name}={value}"));
        }
        let answer = probe
            .arg("-r")
            .arg(r#"echo (extension_loaded('xdebug') && in_array('coverage', explode(',', (string) ini_get('xdebug.mode')), true)) || function_exists('pcov\start') ? 'yes' : 'no';"#)
            .output()
            .map_err(|e| format!("{php} did not start: {e}"))?;
        if String::from_utf8_lossy(&answer.stdout).trim() == "yes" {
            return Ok(settings
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect());
        }
    }
    Err(format!(
        "coverage needs Xdebug or pcov, and {php} loads neither, by its php.ini or by name (`-d zend_extension=xdebug`, `-d extension=pcov`)"
    ))
}

/// The folder the runners write their artifacts to, emptied.
pub fn prepare(cache: &Path) -> Result<PathBuf, String> {
    let dir = cache.join("coverage.tmp");
    if dir.exists() {
        fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir)
}

/// Where the runner of `file` writes its artifact.
pub fn artifact(dir: &Path, file: &str) -> PathBuf {
    dir.join(format!("{}.json", file.replace('/', "__")))
}

/// The run's coverage, merged.
#[derive(Default)]
pub struct Merged {
    /// test id ⇒ source file ⇒ lines it ran
    tests: BTreeMap<String, BTreeMap<String, Vec<u64>>>,
    /// source file ⇒ every line the driver reported
    executable: BTreeMap<String, BTreeSet<u64>>,
    /// test id ⇒ other project files it ran
    loaded: BTreeMap<String, Vec<String>>,
    hashes: BTreeMap<String, String>,
}

impl Merged {
    /// Every runner's artifact, or which ones are missing.
    pub fn read(dir: &Path, files: &[String]) -> Result<Self, String> {
        let mut merged = Self::default();
        let mut missing = Vec::new();
        for file in files {
            let Ok(text) = fs::read_to_string(artifact(dir, file)) else {
                missing.push(file.as_str());
                continue;
            };
            let part: Value =
                serde_json::from_str(&text).map_err(|e| format!("the coverage of {file}: {e}"))?;
            for (id, by_file) in object(&part["tests"]) {
                let entry = merged.tests.entry(id.clone()).or_default();
                for (source, lines) in object(by_file) {
                    entry.insert(source.clone(), numbers(lines));
                }
            }
            for (source, lines) in object(&part["executable"]) {
                merged
                    .executable
                    .entry(source.clone())
                    .or_default()
                    .extend(numbers(lines));
            }
            for (id, others) in object(&part["loaded"]) {
                merged.loaded.insert(id.clone(), texts(others));
            }
            for (path, hash) in object(&part["hashes"]) {
                if let Some(hash) = hash.as_str() {
                    merged.hashes.insert(path.clone(), hash.to_owned());
                }
            }
        }
        if missing.is_empty() {
            Ok(merged)
        } else {
            Err(format!(
                "no coverage came from {}: a run judged on part of its files is not judged",
                missing.join(", ")
            ))
        }
    }

    /// Writes `coverage-lines.json` and unions this run's edges into `coverage-map.json`.
    pub fn write(&self, cache: &Path, root: &Path) -> Result<(), String> {
        let lines = json!({
            "version": 2,
            "tests": self.tests,
            "executable": self.executable,
            "loaded": self.loaded,
            "hashes": self.hashes,
        });
        replace(&cache.join("coverage-lines.json"), &lines)?;

        let path = cache.join("coverage-map.json");
        let old = fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok());
        let old = old
            .filter(|map| map["version"] == 2)
            .unwrap_or_else(|| json!({}));
        let mut edges: BTreeMap<String, Vec<String>> = object(&old["edges"])
            .map(|(test, files)| (test.clone(), texts(files)))
            .collect();
        let mut seen: BTreeMap<String, BTreeSet<String>> = edges
            .iter()
            .map(|(test, files)| (test.clone(), files.iter().cloned().collect()))
            .collect();
        let mut hashes: BTreeMap<String, String> = object(&old["hashes"])
            .filter_map(|(file, hash)| hash.as_str().map(|hash| (file.clone(), hash.to_owned())))
            .collect();
        for (id, by_file) in &self.tests {
            let test = id.split("::").next().unwrap_or(id).to_owned();
            let known = edges.entry(test.clone()).or_default();
            let known_set = seen.entry(test).or_default();
            for source in by_file.keys() {
                if known_set.insert(source.clone()) {
                    known.push(source.clone());
                }
            }
        }
        edges.retain(|test, _| root.join(test).is_file());
        for (path, hash) in &self.hashes {
            hashes.insert(path.clone(), hash.clone());
        }
        replace(
            &path,
            &json!({ "version": 2, "edges": edges, "hashes": hashes }),
        )
    }

    /// Every source file's covered lines, unioned across the tests that ran it.
    fn covered_by_file(&self) -> BTreeMap<&str, BTreeSet<u64>> {
        let mut covered: BTreeMap<&str, BTreeSet<u64>> = BTreeMap::new();
        for by_file in self.tests.values() {
            for (file, lines) in by_file {
                covered
                    .entry(file.as_str())
                    .or_default()
                    .extend(lines.iter().copied());
            }
        }
        covered
    }

    /// Total covered and executable lines, for --min.
    pub fn totals(&self) -> (usize, usize) {
        let covered_by_file = self.covered_by_file();
        let mut covered = 0usize;
        let mut total = 0usize;
        for (file, executable) in &self.executable {
            total += executable.len();
            if let Some(hit) = covered_by_file.get(file.as_str()) {
                covered += executable.iter().filter(|line| hit.contains(line)).count();
            }
        }
        (covered, total)
    }

    /// Writes the requested coverage documents (Clover, OpenClover, Cobertura, Crap4J).
    pub fn write_reports(
        &self,
        outputs: &BTreeMap<String, PathBuf>,
        _root: &Path,
    ) -> Result<(), String> {
        let covered_by_file = self.covered_by_file();
        let (hit, all) = self.totals();
        for (flag, path) in outputs {
            let rate = if all == 0 {
                0.0
            } else {
                hit as f64 / all as f64
            };
            let mut xml = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
            match flag.as_str() {
                "clover" | "openclover" => {
                    xml.push_str(&format!(
                        "<coverage generated=\"0\"><project timestamp=\"0\" name=\"crucible\"><metrics statements=\"{all}\" coveredstatements=\"{hit}\"/>"
                    ));
                    for (file, executable) in &self.executable {
                        push_metrics(
                            &mut xml,
                            &format!("<file name=\"{file}\">"),
                            executable,
                            covered_by_file.get(file.as_str()),
                            |line, count| {
                                format!("<line num=\"{line}\" type=\"stmt\" count=\"{count}\"/>")
                            },
                            "</file>",
                        );
                    }
                    xml.push_str("</project></coverage>");
                }
                "cobertura" => {
                    xml.push_str(&format!(
                        "<coverage line-rate=\"{rate:.4}\" branch-rate=\"0\" lines-covered=\"{hit}\" lines-valid=\"{all}\" version=\"crucible\"><packages><package name=\"crucible\"><classes>"
                    ));
                    for (file, executable) in &self.executable {
                        push_metrics(
                            &mut xml,
                            &format!("<class name=\"{file}\" filename=\"{file}\"><lines>"),
                            executable,
                            covered_by_file.get(file.as_str()),
                            |line, count| format!("<line number=\"{line}\" hits=\"{count}\"/>"),
                            "</lines></class>",
                        );
                    }
                    xml.push_str("</classes></package></packages></coverage>");
                }
                _ => {
                    xml.push_str(&format!(
                        "<crap_result><project name=\"crucible\"><metrics covered=\"{hit}\" total=\"{all}\" crap=\"{:.2}\"/></project><methods/></crap_result>",
                        rate * 100.0
                    ));
                }
            }
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
            }
            fs::write(path, xml).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        Ok(())
    }

    /// The report, and whether every target holds its floor.
    pub fn report(
        &self,
        out: &mut impl Write,
        root: &Path,
        declared: &Declared,
    ) -> io::Result<bool> {
        let ran = self.covered_by_file();
        let score = |file: &str| -> (usize, usize, Vec<u64>) {
            let executable = &self.executable[file];
            let covered = ran.get(file);
            let missed: Vec<u64> = executable
                .iter()
                .copied()
                .filter(|line| !covered.is_some_and(|c| c.contains(line)))
                .collect();
            (executable.len() - missed.len(), executable.len(), missed)
        };

        writeln!(out, "Coverage")?;
        let (mut covered, mut total) = (0, 0);
        let mut scores: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
        for file in self.executable.keys() {
            let (hit, all, missed) = score(file);
            scores.insert(file.as_str(), (hit, all));
            covered += hit;
            total += all;
            if !missed.is_empty() {
                writeln!(out, "  {:>7}  {file}  {}", percent(hit, all), runs(&missed))?;
            }
        }

        let mut holds = true;
        for (name, target) in &declared.coverage {
            let prefix = format!("{}/", target.path);
            let (hit, all) = scores
                .iter()
                .filter(|(file, _)| file.starts_with(&prefix))
                .map(|(_, (hit, all))| (*hit, *all))
                .fold((0, 0), |(h, a), (hit, all)| (h + hit, a + all));
            let floored = floored(hit, all);
            let verdict = if all == 0 {
                holds = false;
                "no line of it ran or loaded: a floor over nothing judges nothing".to_owned()
            } else if floored < target.min {
                holds = false;
                format!("under its floor of {:.2}%", target.min)
            } else {
                format!("floor {:.2}%", target.min)
            };
            writeln!(
                out,
                "  {name:<14} {:>7}  {hit}/{all} lines, {verdict}",
                percent(hit, all)
            )?;
        }
        writeln!(
            out,
            "  {:<14} {:>7}  {covered}/{total} lines",
            "total",
            percent(covered, total)
        )?;

        let unloaded = unloaded(root, declared, &self.executable);
        if !unloaded.is_empty() {
            writeln!(
                out,
                "  {} source files no test loaded, not counted: {}",
                unloaded.len(),
                unloaded.join(", ")
            )?;
        }
        Ok(holds)
    }
}

fn push_metrics(
    xml: &mut String,
    open: &str,
    executable: &BTreeSet<u64>,
    ran: Option<&BTreeSet<u64>>,
    line: impl Fn(u64, usize) -> String,
    close: &str,
) {
    xml.push_str(open);
    for number in executable {
        let count = usize::from(ran.is_some_and(|r| r.contains(number)));
        xml.push_str(&line(*number, count));
    }
    xml.push_str(close);
}

/// The share, floored at two places.
fn floored(hit: usize, all: usize) -> f64 {
    if all == 0 {
        return 0.0;
    }
    (hit as f64 * 10_000.0 / all as f64).floor() / 100.0
}

fn percent(hit: usize, all: usize) -> String {
    format!("{:.2}%", floored(hit, all))
}

/// Lines as runs: `12..18, 30`.
fn runs(lines: &[u64]) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        let start = lines[at];
        let mut end = start;
        while at + 1 < lines.len() && lines[at + 1] == end + 1 {
            at += 1;
            end = lines[at];
        }
        parts.push(if start == end {
            start.to_string()
        } else {
            format!("{start}..{end}")
        });
        at += 1;
    }
    parts.join(", ")
}

/// The PHP files under the declared source no test loaded.
fn unloaded(
    root: &Path,
    declared: &Declared,
    seen: &BTreeMap<String, BTreeSet<u64>>,
) -> Vec<String> {
    fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, found);
            } else if path.extension().is_some_and(|ext| ext == "php") {
                found.push(path);
            }
        }
    }
    let mut found = Vec::new();
    for folder in &declared.source {
        walk(&root.join(folder), &mut found);
    }
    let mut names: Vec<String> = found
        .iter()
        .filter_map(|path| path.strip_prefix(root).ok())
        .map(crate::paths::slashed)
        .filter(|file| !seen.contains_key(file))
        .collect();
    names.sort();
    names
}

fn replace(path: &Path, value: &Value) -> Result<(), String> {
    crate::cache::replace(path, &value.to_string())
}

fn object(value: &Value) -> impl Iterator<Item = (&String, &Value)> {
    value.as_object().into_iter().flat_map(Map::iter)
}

fn numbers(value: &Value) -> Vec<u64> {
    value
        .as_array()
        .map(|list| list.iter().filter_map(Value::as_u64).collect())
        .unwrap_or_default()
}

fn texts(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}
