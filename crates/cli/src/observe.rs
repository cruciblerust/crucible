//! `--observe-types`, as Crucible's DESIGN has it (D-163): each test file's
//! runner loads the declared source with probes in it
//! (`runner/src/Observe`) and writes what each function was called with and
//! returned; this merges them and holds them to the phpdocs. A parameter or
//! return whose phpdoc refused a value a call that returned passed or gave
//! back is a contradiction, named with that value, and the run fails on one.
//! The merge is written as `observed-types.json` under the cache, version 1.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

/// Distinct types kept per slot, as each runner keeps them.
const TYPES: usize = 24;

/// The folder the runners write their artifacts to, emptied.
pub fn prepare(cache: &Path) -> Result<PathBuf, String> {
    let dir = cache.join("observe.tmp");
    if dir.exists() {
        fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir)
}

/// One function over the whole run.
#[derive(Default)]
struct Function {
    file: String,
    line: u64,
    calls: u64,
    /// slot ⇒ type ⇒ calls
    types: BTreeMap<String, BTreeMap<String, u64>>,
    /// slot ⇒ the phpdoc as written, the first value it refused, and how many it did
    contradictions: BTreeMap<String, (String, String, u64)>,
}

/// What every runner saw, merged.
#[derive(Default)]
pub struct Merged {
    functions: BTreeMap<String, Function>,
}

impl Merged {
    /// The artifacts of `files`, in their order; a file whose runner wrote
    /// none, one that did not load, adds nothing.
    pub fn read(dir: &Path, files: &[String]) -> Result<Self, String> {
        let mut merged = Self::default();
        for file in files {
            let path = crate::coverage::artifact(dir, file);
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            let artifact: Value =
                serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
            for (key, seen) in artifact["functions"].as_object().into_iter().flatten() {
                merged.add(key, seen);
            }
        }
        Ok(merged)
    }

    fn add(&mut self, key: &str, seen: &Value) {
        let function = self.functions.entry(key.to_owned()).or_default();
        function.file = seen["file"].as_str().unwrap_or_default().to_owned();
        function.line = seen["line"].as_u64().unwrap_or(0);
        function.calls += seen["calls"].as_u64().unwrap_or(0);
        for (slot, types) in seen["types"].as_object().into_iter().flatten() {
            let kept = function.types.entry(slot.clone()).or_default();
            for (name, calls) in types.as_object().into_iter().flatten() {
                if kept.contains_key(name) || kept.len() < TYPES {
                    *kept.entry(name.clone()).or_default() += calls.as_u64().unwrap_or(0);
                }
            }
        }
        for (slot, refused) in seen["contradictions"].as_object().into_iter().flatten() {
            let text = |field: &str| refused[field].as_str().unwrap_or_default().to_owned();
            let entry = function
                .contradictions
                .entry(slot.clone())
                .or_insert_with(|| (text("written"), text("mismatch"), 0));
            entry.2 += refused["calls"].as_u64().unwrap_or(0);
        }
    }

    /// Writes `observed-types.json` under the cache.
    pub fn write(&self, cache: &Path) -> Result<(), String> {
        let functions: Map<String, Value> = self
            .functions
            .iter()
            .map(|(key, function)| {
                (
                    key.clone(),
                    json!({
                        "file": function.file,
                        "line": function.line,
                        "calls": function.calls,
                        "types": function.types,
                    }),
                )
            })
            .collect();
        let path = cache.join("observed-types.json");
        let text = serde_json::to_string_pretty(&json!({ "version": 1, "functions": functions }))
            .map_err(|e| e.to_string())?;
        crate::cache::replace(&path, &(text + "\n"))
    }

    /// Names each contradiction and counts what was watched; whether none was found.
    pub fn report(&self, out: &mut impl Write) -> io::Result<bool> {
        let calls: u64 = self.functions.values().map(|function| function.calls).sum();
        let mut found = 0;
        writeln!(
            out,
            "Observed types: {} functions, {calls} calls that returned",
            self.functions.len()
        )?;
        for (key, function) in &self.functions {
            for (slot, (written, mismatch, refused)) in &function.contradictions {
                let tag = if slot == "return" {
                    "@return"
                } else {
                    "@param"
                };
                writeln!(
                    out,
                    "  {}:{} {key}() {slot}: {tag} {written}, {mismatch} ({refused} of {} calls)",
                    function.file, function.line, function.calls
                )?;
                found += 1;
            }
        }
        writeln!(out, "  {found} phpdocs contradicted by a test")?;
        Ok(found == 0)
    }
}
