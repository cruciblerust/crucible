//! `--coverage` on the JavaScript side: V8's precise coverage, as the runner
//! took it per test, turned into the lines each test ran, in the artifact
//! the PHP runners write (`crates/php/runner/src/Coverage.php`): `tests`
//! (id ⇒ source file ⇒ lines run), `executable` (source file ⇒ its
//! executable lines) and `loaded` (id ⇒ other project files it ran). The
//! CLI adds the hashes.
//!
//! A line is executable when a statement starts on it, as Oxc parses the
//! file (a `.vue` file's `<script>` blocks): not an import, a type, a
//! comment or a brace. A test ran it when V8 counted the innermost range
//! holding the statement's start above zero. A module Vite transformed is
//! read back through the inline source map V8 was given with it; one Node
//! loaded is its own source (Node strips types to whitespace, so offsets
//! hold).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxc_allocator::Allocator;
use oxc_ast::ast::Statement;
use oxc_ast_visit::{Visit, walk};
use oxc_parser::Parser;
use oxc_span::{GetSpan, SourceType};
use serde_json::{Map, Value, json};

/// One V8 range: start and end, in UTF-16 units of the script, and its count.
#[derive(Debug, Clone, Copy)]
struct Range {
    start: usize,
    end: usize,
    count: u64,
}

/// A script V8 ran: its text, and where its lines came from.
struct Script {
    /// UTF-16 offset of each line's start.
    starts: Vec<usize>,
    /// Original line (0-based) ⇒ first generated (line, column), from its
    /// inline source map; none when the script is its own source.
    map: Option<BTreeMap<usize, (usize, usize)>>,
}

impl Script {
    fn new(source: &str) -> Self {
        let mut starts = vec![0];
        let mut offset = 0;
        for unit in source.encode_utf16() {
            offset += 1;
            if unit == u16::from(b'\n') {
                starts.push(offset);
            }
        }
        Self {
            starts,
            map: inline_map(source),
        }
    }

    /// The UTF-16 offset in the script where original `(line, column)` runs.
    fn offset(&self, line: usize, column: usize) -> Option<usize> {
        let (line, column) = match &self.map {
            Some(map) => *map.get(&line)?,
            None => (line, column),
        };
        Some(self.starts.get(line)? + column)
    }
}

/// A script's statements as (offset in the script, line), sorted by offset.
type Placed = Vec<(usize, usize)>;

/// Turns raw coverage into artifacts, one test file at a time, keeping
/// what files share: each script source (by its hash) with its lines and
/// map read once, and each project file's statements parsed once.
pub struct Converter {
    root: PathBuf,
    /// The folders that hold source; none: every project file that is not a test file.
    source: Vec<String>,
    scripts: HashMap<String, Rc<Script>>,
    /// Path ⇒ its statements' (line, column), sorted.
    statements: HashMap<String, Rc<Vec<(usize, usize)>>>,
    /// (source hash, path) ⇒ each statement's offset in that script, by line.
    placed: HashMap<(String, String), Rc<Placed>>,
}

impl Converter {
    pub fn new(root: &Path, source: &[String]) -> Self {
        Self {
            root: root.to_owned(),
            source: source.to_vec(),
            scripts: HashMap::new(),
            statements: HashMap::new(),
            placed: HashMap::new(),
        }
    }

    /// The artifact for one test file's raw coverage (`raw`, the runner's
    /// `<file>.v8.json`); `dir` holds the `sources/` it names.
    pub fn convert(&mut self, dir: &Path, raw: &Value) -> Value {
        // Script id ⇒ (its source's hash, its path).
        let mut named: HashMap<String, (String, String)> = HashMap::new();
        for (id, script) in raw["scripts"].as_object().into_iter().flatten() {
            let (Some(path), Some(hash)) = (script["path"].as_str(), script["source"].as_str())
            else {
                continue;
            };
            if !self.scripts.contains_key(hash) {
                let Ok(text) = fs::read_to_string(dir.join("sources").join(hash)) else {
                    continue;
                };
                self.scripts
                    .insert(hash.to_owned(), Rc::new(Script::new(&text)));
            }
            named.insert(id.clone(), (hash.to_owned(), path.to_owned()));
        }
        let mut tests: Map<String, Value> = Map::new();
        let mut loaded: Map<String, Value> = Map::new();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for (id, taken) in raw["tests"].as_object().into_iter().flatten() {
            let mut ran: BTreeMap<String, BTreeSet<u64>> = BTreeMap::new();
            for entry in taken.as_array().into_iter().flatten() {
                let Some((hash, path)) = entry["script"].as_str().and_then(|s| named.get(s)) else {
                    continue;
                };
                seen.insert(path.clone());
                let placed = self.placed(hash, path);
                let lines = ran.entry(path.clone()).or_default();
                lines.extend(run_lines(&placed, ranges(&entry["ranges"])));
            }
            let mut by_file = Map::new();
            let mut others = Vec::new();
            for (path, lines) in ran {
                if lines.is_empty() {
                    continue;
                }
                if is_source(&path, &self.source) {
                    by_file.insert(path, json!(lines));
                } else {
                    others.push(Value::from(path));
                }
            }
            if !by_file.is_empty() {
                tests.insert(id.clone(), Value::Object(by_file));
            }
            if !others.is_empty() {
                loaded.insert(id.clone(), Value::Array(others));
            }
        }
        let mut executable: BTreeMap<String, BTreeSet<u64>> = BTreeMap::new();
        let sources: Vec<String> = seen
            .into_iter()
            .filter(|path| is_source(path, &self.source))
            .collect();
        for path in &sources {
            let starts = self.statements(path);
            executable.insert(
                path.clone(),
                starts.iter().map(|(line, _)| *line as u64 + 1).collect(),
            );
        }
        json!({ "tests": tests, "executable": executable, "loaded": loaded })
    }

    fn statements(&mut self, path: &str) -> Rc<Vec<(usize, usize)>> {
        let root = &self.root;
        self.statements
            .entry(path.to_owned())
            .or_insert_with(|| Rc::new(statement_starts(&root.join(path))))
            .clone()
    }

    /// Each statement of `path` as (offset in the script, line), sorted by offset.
    fn placed(&mut self, hash: &str, path: &str) -> Rc<Vec<(usize, usize)>> {
        let key = (hash.to_owned(), path.to_owned());
        if let Some(placed) = self.placed.get(&key) {
            return placed.clone();
        }
        let starts = self.statements(path);
        let script = self.scripts[hash].clone();
        let mut placed: Vec<(usize, usize)> = starts
            .iter()
            .filter_map(|&(line, column)| script.offset(line, column).map(|offset| (offset, line)))
            .collect();
        placed.sort_unstable();
        let placed = Rc::new(placed);
        self.placed.insert(key, placed.clone());
        placed
    }
}

/// The lines (1-based) whose statement start the innermost range holding it
/// counted above zero: one sweep over both, sorted. V8's ranges nest.
fn run_lines(placed: &[(usize, usize)], mut ranges: Vec<Range>) -> Vec<u64> {
    ranges.sort_unstable_by_key(|range| (range.start, std::cmp::Reverse(range.end)));
    let mut lines = Vec::new();
    let mut open: Vec<Range> = Vec::new();
    let mut next = 0;
    for &(offset, line) in placed {
        while next < ranges.len() && ranges[next].start <= offset {
            let range = ranges[next];
            while open.last().is_some_and(|top| top.end <= range.start) {
                open.pop();
            }
            open.push(range);
            next += 1;
        }
        while open.last().is_some_and(|top| top.end <= offset) {
            open.pop();
        }
        if open.last().is_some_and(|top| top.count > 0) {
            lines.push(line as u64 + 1);
        }
    }
    lines
}

fn is_source(path: &str, source: &[String]) -> bool {
    if source.is_empty() {
        return !crate::is_test_file(path);
    }
    source.iter().any(|folder| {
        path.strip_prefix(folder.trim_end_matches('/'))
            .is_some_and(|rest| rest.starts_with('/'))
    })
}

fn ranges(value: &Value) -> Vec<Range> {
    let flat: Vec<usize> = value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|n| n.as_u64().and_then(|n| usize::try_from(n).ok()))
        .collect();
    flat.as_chunks::<3>()
        .0
        .iter()
        .map(|&[start, end, count]| Range {
            start,
            end,
            count: count as u64,
        })
        .collect()
}

/// Where each statement of the file starts, as (line, UTF-16 column), both 0-based.
fn statement_starts(path: &Path) -> Vec<(usize, usize)> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let name = path.to_string_lossy();
    let blocks: Vec<(usize, String, SourceType)> = if name.ends_with(".vue") {
        crate::graph::vue_blocks(&text)
    } else {
        match SourceType::from_path(path) {
            Ok(kind) => vec![(0, text, kind)],
            Err(_) => return Vec::new(),
        }
    };
    let mut found = BTreeSet::new();
    for (line_offset, block, kind) in blocks {
        let allocator = Allocator::default();
        let parsed = Parser::new(&allocator, &block, kind).parse();
        if parsed.fatal_error {
            continue;
        }
        let mut starts = Starts::default();
        starts.visit_program(&parsed.program);
        let lines = line_starts(&block);
        for offset in starts.offsets {
            let line = lines.partition_point(|start| *start <= offset) - 1;
            let column = block[lines[line] as usize..offset as usize]
                .encode_utf16()
                .count();
            found.insert((line + line_offset, column));
        }
    }
    // One statement a line is enough to say the line ran.
    let mut seen = BTreeSet::new();
    found
        .into_iter()
        .filter(|(line, _)| seen.insert(*line))
        .collect()
}

fn line_starts(text: &str) -> Vec<u32> {
    std::iter::once(0)
        .chain(
            text.match_indices('\n')
                .map(|(at, _)| u32::try_from(at + 1).unwrap_or(u32::MAX)),
        )
        .collect()
}

/// The byte offsets where statements start that run: not imports, exports
/// of names, types, declarations of functions or classes (their bodies'
/// statements count), blocks or empty statements. A variable declaration
/// counts wherever it is, `export const` included.
#[derive(Default)]
struct Starts {
    offsets: Vec<u32>,
}

impl<'a> Visit<'a> for Starts {
    fn visit_statement(&mut self, it: &Statement<'a>) {
        let counted = match it {
            Statement::BlockStatement(_)
            | Statement::EmptyStatement(_)
            | Statement::VariableDeclaration(_) => false,
            Statement::ExportDefaultDeclaration(export) => export.declaration.is_expression(),
            Statement::TSEnumDeclaration(_) => true,
            _ => !it.is_declaration() && !it.is_module_declaration(),
        };
        if counted {
            self.offsets.push(it.span().start);
        }
        walk::walk_statement(self, it);
    }

    fn visit_variable_declaration(&mut self, it: &oxc_ast::ast::VariableDeclaration<'a>) {
        if !it.declare {
            self.offsets.push(it.span.start);
        }
        walk::walk_variable_declaration(self, it);
    }
}

/// A script's inline source map, decoded to where each original line first
/// shows in the script; none when it has none.
fn inline_map(source: &str) -> Option<BTreeMap<usize, (usize, usize)>> {
    const MARK: &str = "sourceMappingURL=data:application/json;";
    let at = source.rfind(MARK)? + MARK.len();
    let rest = &source[at..];
    let rest = rest.strip_prefix("charset=utf-8;").unwrap_or(rest);
    let encoded = rest.strip_prefix("base64,")?;
    let encoded: String = encoded
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '='))
        .collect();
    let decoded = base64(&encoded)?;
    let map: Value = serde_json::from_slice(&decoded).ok()?;
    let mappings = map["mappings"].as_str()?;
    let mut first: BTreeMap<usize, (usize, usize)> = BTreeMap::new();
    let (mut original_line, mut source_index, mut original_column) = (0i64, 0i64, 0i64);
    for (generated_line, segments) in mappings.split(';').enumerate() {
        let mut generated_column = 0i64;
        for segment in segments.split(',').filter(|s| !s.is_empty()) {
            let values = vlq(segment)?;
            generated_column += values[0];
            if values.len() >= 4 {
                source_index += values[1];
                original_line += values[2];
                original_column += values[3];
                // The map names one source here (the module); a second is not this file.
                if source_index == 0 {
                    let place = (generated_line, usize::try_from(generated_column).ok()?);
                    first
                        .entry(usize::try_from(original_line).ok()?)
                        .or_insert(place);
                }
            }
        }
    }
    let _ = original_column;
    Some(first)
}

fn vlq(segment: &str) -> Option<Vec<i64>> {
    let mut values = Vec::new();
    let (mut value, mut shift) = (0i64, 0u32);
    for c in segment.bytes() {
        let digit = i64::from(base64_digit(c)?);
        value |= (digit & 31) << shift;
        if digit & 32 == 0 {
            values.push(if value & 1 == 1 {
                -(value >> 1)
            } else {
                value >> 1
            });
            value = 0;
            shift = 0;
        } else {
            shift += 5;
        }
    }
    (!values.is_empty()).then_some(values)
}

fn base64_digit(c: u8) -> Option<u8> {
    Some(match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => return None,
    })
}

fn base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut buffer, mut bits) = (0u32, 0u32);
    for c in text.bytes().filter(|c| *c != b'=') {
        buffer = (buffer << 6) | u32::from(base64_digit(c)?);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(u8::try_from((buffer >> bits) & 0xff).ok()?);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_innermost_range_decides() {
        let range = |start, end, count| Range { start, end, count };
        let ranges = vec![
            range(0, 100, 1),
            range(10, 20, 0),
            range(30, 60, 2),
            range(60, 90, 0),
            range(40, 50, 0),
        ];
        // Statements at 5 (run), 15 (an uncalled block), 35 (run), 45 (nested zero),
        // 60 (the zero sibling's first offset), 95 (run), 100 (outside every range).
        let placed = [
            (5, 0),
            (15, 1),
            (35, 2),
            (45, 3),
            (60, 4),
            (95, 5),
            (100, 6),
        ];
        assert_eq!(run_lines(&placed, ranges), [1, 3, 6]);
    }

    #[test]
    fn executable_lines_are_statements_not_imports_types_or_braces() {
        let dir = std::env::temp_dir().join(format!("crucible-js-cov-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.ts");
        fs::write(
            &file,
            "import { x } from './x.js';\n\
             type T = number;\n\
             interface I { a: T }\n\
             export function f(n: T): T {\n\
             \x20 if (n > 0) {\n\
             \x20   return n;\n\
             \x20 }\n\
             \x20 return -n;\n\
             }\n\
             // a comment\n\
             export const y = f(x);\n",
        )
        .unwrap();
        let lines: Vec<usize> = statement_starts(&file)
            .into_iter()
            .map(|(line, _)| line + 1)
            .collect();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(lines, [5, 6, 8, 11]);
    }

    #[test]
    fn a_base64_vlq_map_is_read_to_each_original_lines_first_place() {
        // "AAAA;AACA": generated line 0 col 0 ⇒ original 0; generated line 1 col 0 ⇒ original 1.
        let map = r#"{"version":3,"sources":["a.ts"],"mappings":"AAAA;AACA"}"#;
        let encoded = {
            const TABLE: &[u8] =
                b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
            let bytes = map.as_bytes();
            let mut out = String::new();
            for chunk in bytes.chunks(3) {
                let b = [
                    chunk[0],
                    *chunk.get(1).unwrap_or(&0),
                    *chunk.get(2).unwrap_or(&0),
                ];
                let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
                for i in 0..4 {
                    if i <= chunk.len() {
                        out.push(TABLE[((n >> (18 - 6 * i)) & 63) as usize] as char);
                    } else {
                        out.push('=');
                    }
                }
            }
            out
        };
        let source = format!(
            "(header\n) {{\nx;\ny;\n//# sourceMappingURL=data:application/json;base64,{encoded}\n}})"
        );
        let read = inline_map(&source).unwrap();
        assert_eq!(read.get(&0), Some(&(0, 0)));
        assert_eq!(read.get(&1), Some(&(1, 0)));
    }
}
