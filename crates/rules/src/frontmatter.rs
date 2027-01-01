//! The YAML frontmatter subset shared by Crucible's sides: Markdown files may
//! open with `---` frontmatter; this parses maps, lists, flow []/{}, scalars,
//! and nothing else, without a YAML dependency. The CLI uses it for run
//! declarations and JS context; the Rust side for `CRUCIBLE_META_*` env.

use serde_json::{Map, Value};
use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// The YAML frontmatter block at the top of a Markdown file, if there is one.
pub fn frontmatter_block(markdown: &str) -> Result<Option<String>, String> {
    let mut lines = markdown.lines();
    let Some(first) = lines.next() else {
        return Ok(None);
    };
    if first.trim_end() != "---" {
        return Ok(None);
    }
    let mut body = String::new();
    for line in lines {
        if matches!(line.trim(), "---" | "...") {
            return Ok(Some(body));
        }
        body.push_str(line);
        body.push('\n');
    }
    Err("crucible.md's frontmatter opens with --- and never closes".to_owned())
}

fn yaml_separators(text: &str, wanted: char) -> Vec<usize> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut quote = None;
    let mut depth = 0usize;
    let mut i = 0;
    while i < bytes.len() {
        let ch = bytes[i] as char;
        if let Some(q) = quote {
            if ch == '\\' && q == '"' {
                i += 1;
            } else if ch == q {
                quote = None;
            }
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
        } else if ch == '[' || ch == '{' {
            depth += 1;
        } else if ch == ']' || ch == '}' {
            depth = depth.saturating_sub(1);
        } else if ch == wanted && depth == 0 {
            found.push(i);
        }
        i += 1;
    }
    found
}

fn yaml_colon(text: &str) -> Option<usize> {
    yaml_separators(text, ':').into_iter().next()
}

fn yaml_split(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0usize;
    for at in yaml_separators(text, ',') {
        parts.push(text[start..at].trim());
        start = at + 1;
    }
    parts.push(text[start..].trim());
    parts.into_iter().filter(|part| !part.is_empty()).collect()
}

fn yaml_scalar(text: &str) -> Result<Value, String> {
    let text = text.trim();
    if text.is_empty() || matches!(text, "null" | "~") {
        return Ok(Value::Null);
    }
    if matches!(text, "true" | "false") {
        return Ok(Value::Bool(text == "true"));
    }
    if text.starts_with('[') && !text.ends_with(']') {
        return Err(format!(
            "crucible.md frontmatter list is not closed: {text}"
        ));
    }
    if text.starts_with('{') && !text.ends_with('}') {
        return Err(format!("crucible.md frontmatter map is not closed: {text}"));
    }
    if let Some(inner) = text
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
    {
        let inner = inner.trim();
        if inner.is_empty() {
            return Ok(Value::Array(Vec::new()));
        }
        let mut values = Vec::new();
        for part in yaml_split(inner) {
            values.push(yaml_scalar(part)?);
        }
        return Ok(Value::Array(values));
    }
    if let Some(inner) = text
        .strip_prefix('{')
        .and_then(|rest| rest.strip_suffix('}'))
    {
        let inner = inner.trim();
        let mut map = Map::new();
        if inner.is_empty() {
            return Ok(Value::Object(map));
        }
        for part in yaml_split(inner) {
            let Some(colon) = yaml_colon(part) else {
                return Err(format!(
                    "crucible.md frontmatter flow map entry is no `key: value`: {part}"
                ));
            };
            let key = part[..colon].trim();
            let key = key
                .strip_prefix('"')
                .and_then(|k| k.strip_suffix('"'))
                .or_else(|| key.strip_prefix('\'').and_then(|k| k.strip_suffix('\'')))
                .unwrap_or(key);
            map.insert(key.to_owned(), yaml_scalar(&part[colon + 1..])?);
        }
        return Ok(Value::Object(map));
    }
    if text.starts_with('"')
        && text.ends_with('"')
        && text.len() >= 2
        && let Ok(decoded) = serde_json::from_str::<String>(text)
    {
        return Ok(Value::String(decoded));
    }
    if text.starts_with('\'') && text.ends_with('\'') && text.len() >= 2 {
        return Ok(Value::String(text[1..text.len() - 1].replace("''", "'")));
    }
    if let Ok(number) = text.parse::<i64>() {
        return Ok(Value::from(number));
    }
    if let Ok(number) = text.parse::<f64>()
        && (text.contains('.') || text.contains(['e', 'E']))
    {
        return Ok(Value::from(number));
    }
    Ok(Value::String(text.to_owned()))
}

struct YamlLine<'a> {
    indent: usize,
    text: &'a str,
}

fn yaml_block(lines: &[YamlLine<'_>], at: &mut usize, indent: usize) -> Result<Value, String> {
    if *at >= lines.len() {
        return Ok(Value::Null);
    }
    if lines[*at].indent != indent {
        return Err("crucible.md frontmatter indentation is inconsistent".to_owned());
    }
    let first = lines[*at].text;
    if first.starts_with("- ") || first == "-" {
        let mut items = Vec::new();
        while *at < lines.len()
            && lines[*at].indent == indent
            && (lines[*at].text.starts_with("- ") || lines[*at].text == "-")
        {
            let rest = lines[*at].text[1..].trim();
            *at += 1;
            if rest.is_empty() {
                if *at < lines.len() && lines[*at].indent > indent {
                    let inner = lines[*at].indent;
                    items.push(yaml_block(lines, at, inner)?);
                } else {
                    items.push(Value::Null);
                }
            } else {
                items.push(yaml_scalar(rest)?);
            }
        }
        if *at < lines.len() && lines[*at].indent > indent {
            return Err(format!(
                "crucible.md frontmatter has an unexpected indented line: {}",
                lines[*at].text
            ));
        }
        return Ok(Value::Array(items));
    }

    let mut map = Map::new();
    while *at < lines.len()
        && lines[*at].indent == indent
        && !lines[*at].text.starts_with("- ")
        && lines[*at].text != "-"
    {
        let text = lines[*at].text;
        let Some(colon) = yaml_colon(text) else {
            return Err(format!(
                "crucible.md frontmatter line is no `key: value`: {text}"
            ));
        };
        let key = text[..colon].trim();
        let key = key
            .strip_prefix('"')
            .and_then(|k| k.strip_suffix('"'))
            .or_else(|| key.strip_prefix('\'').and_then(|k| k.strip_suffix('\'')))
            .unwrap_or(key);
        if key.is_empty() {
            return Err(format!("crucible.md frontmatter line has no key: {text}"));
        }
        let rest = text[colon + 1..].trim();
        *at += 1;
        let value = if rest.is_empty() {
            if *at < lines.len() && lines[*at].indent > indent {
                let inner = lines[*at].indent;
                yaml_block(lines, at, inner)?
            } else {
                Value::Null
            }
        } else {
            yaml_scalar(rest)?
        };
        map.insert(key.to_owned(), value);
    }
    if *at < lines.len() && lines[*at].indent > indent {
        return Err(format!(
            "crucible.md frontmatter has an unexpected indented line: {}",
            lines[*at].text
        ));
    }
    Ok(Value::Object(map))
}

pub fn parse_yaml(text: &str) -> Result<Value, String> {
    let mut lines = Vec::new();
    for raw in text.lines() {
        let raw = raw.trim_end();
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = raw.len() - raw.trim_start_matches(' ').len();
        lines.push(YamlLine {
            indent,
            text: raw.trim_start_matches(' '),
        });
    }
    if lines.is_empty() {
        return Ok(Value::Object(Map::new()));
    }
    let first = lines[0].indent;
    let mut at = 0;
    let value = yaml_block(&lines, &mut at, first)?;
    if at != lines.len() {
        return Err(format!(
            "crucible.md frontmatter has a line at an unexpected indentation: {}",
            lines[at].text
        ));
    }
    if !value.is_object() {
        return Err("crucible.md frontmatter is no mapping of keys to values".to_owned());
    }
    Ok(value)
}

/// The engine keys that live under `crucible:` in the namespaced shape.
const CRUCIBLE_KEYS: &[&str] = &[
    "uses",
    "datasets",
    "group",
    "skip",
    "alone",
    "tags",
    "refs",
    "vars",
    "fixtures",
    "cells",
    "cache",
    "js_runner",
];

/// Turn the namespaced frontmatter (`crucible:` + `meta:`) into the flat map
/// the runners read (`vars` promotion still happens in `context_for` and the
/// PHP runner's `Context::values`). Old flat frontmatter is refused by name.
pub fn normalize_frontmatter(raw: Map<String, Value>) -> Result<Map<String, Value>, String> {
    if raw.is_empty() {
        return Ok(raw);
    }
    // Old run-declaration keys in a root scope are ignored (the CLI warns and
    // points at crucible.toml); they are not frontmatter context.
    let mut raw = raw;
    raw.retain(|key, _| !LEGACY_DECLARATION_KEYS.contains(&key.as_str()));
    if raw.is_empty() {
        return Ok(raw);
    }
    for key in raw.keys() {
        if key == "crucible" || key == "meta" {
            continue;
        }
        if CRUCIBLE_KEYS.contains(&key.as_str()) {
            return Err(format!(
                "frontmatter uses the old flat shape (found `{key}`): put engine keys under `crucible:` and custom context under `meta:` — see BREAKING-CHANGES.md"
            ));
        }
        return Err(format!(
            "frontmatter key `{key}` is not allowed at the top level: custom context belongs under `meta:` — see BREAKING-CHANGES.md"
        ));
    }
    let value = Value::Object(raw);
    crate::schema::validate_frontmatter(&value).map_err(|why| {
        format!(
            "frontmatter does not match the Crucible frontmatter schema: {why} — see BREAKING-CHANGES.md"
        )
    })?;
    let Value::Object(mut raw) = value else {
        unreachable!("a mapping was just built")
    };
    let mut flat = Map::new();
    if let Some(Value::Object(meta)) = raw.remove("meta") {
        for (key, value) in meta {
            flat.insert(key, value);
        }
    }
    if let Some(Value::Object(crucible)) = raw.remove("crucible") {
        for (key, value) in crucible {
            flat.insert(key, value);
        }
    }
    Ok(flat)
}

/// The normalized flat frontmatter of `markdown` as an object, or None when
/// there is none. The raw YAML must use the namespaced `crucible:`/`meta:`
/// shape; see `normalize_frontmatter`.
pub fn frontmatter_values(markdown: &str) -> Result<Option<Map<String, Value>>, String> {
    let Some(yaml) = frontmatter_block(markdown)? else {
        return Ok(None);
    };
    let value = parse_yaml(&yaml)?;
    match value {
        Value::Object(map) => normalize_frontmatter(map).map(Some),
        _ => Err("Markdown frontmatter is no mapping of keys to values".to_owned()),
    }
}

pub fn merge_context(base: &mut Map<String, Value>, over: &Map<String, Value>) {
    for (key, value) in over {
        let merged = match (base.get(key), value) {
            (Some(Value::Object(old)), Value::Object(new)) => {
                let mut merged = old.clone();
                merge_context(&mut merged, new);
                Value::Object(merged)
            }
            _ => value.clone(),
        };
        base.insert(key.clone(), merged);
    }
}

/// The run-declaration keys that used to live in root `crucible.md` before
/// `crucible.toml` became the one project configuration. A root scope that
/// still carries them is warned about, not failed: arbitrary context keys are
/// still allowed in frontmatter.
const LEGACY_DECLARATION_KEYS: &[&str] = &[
    "bootstrap",
    "declare",
    "source",
    "ini",
    "environment",
    "coverage",
    "checks",
    "impact",
    "js",
    "browser",
    "plugins",
    "cacheDirectory",
    "tests",
    "typeTests",
    "compat",
];

/// Declaration-looking keys left in root `crucible.md` (frontmatter or a
/// JSON fence), for a loud pointer to `crucible.toml`.
pub fn legacy_declaration_keys(root: &Path) -> Vec<String> {
    let path = root.join("crucible.md");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let mut keys = BTreeSet::new();
    if let Ok(Some(yaml)) = frontmatter_block(&text)
        && let Ok(Value::Object(map)) = parse_yaml(&yaml)
    {
        for key in map.keys() {
            if LEGACY_DECLARATION_KEYS.contains(&key.as_str()) {
                keys.insert(key.clone());
            }
        }
    }
    let normalized: Cow<'_, str> = if text.contains("\r\n") {
        Cow::Owned(text.replace("\r\n", "\n"))
    } else {
        Cow::Borrowed(&text)
    };
    let lines: Vec<&str> = normalized.lines().collect();
    for fence in fences(&normalized) {
        if fence.language != "json" || fence.start > lines.len() {
            continue;
        }
        let end = fence.end.min(lines.len());
        let body = lines[fence.start..end].join("\n");
        if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&body) {
            for key in map.keys() {
                if LEGACY_DECLARATION_KEYS.contains(&key.as_str()) {
                    keys.insert(key.clone());
                }
            }
        }
    }
    keys.into_iter().collect()
}

/// Reads the context of many files, parsing each ancestor scope frontmatter
/// (`crucible.md`) once instead of once per file.
pub struct ContextReader {
    root: PathBuf,
    scopes: HashMap<PathBuf, Option<Rc<Map<String, Value>>>>,
}

impl ContextReader {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            scopes: HashMap::new(),
        }
    }

    /// The context `file` reads: ancestor scope frontmatter root first,
    /// `vars` promoted to names of their own, as the PHP runner's
    /// Context::values does.
    pub fn context(&mut self, file: &str) -> Result<Map<String, Value>, String> {
        let root = self.root.clone();
        let mut meta = Map::new();
        let root_scope = root.join("crucible.md");
        if let Some(map) = self.scope(&root_scope)? {
            merge_context(&mut meta, &map);
        }
        let file_dir = Path::new(file).parent().unwrap_or(Path::new(""));
        let mut dir = PathBuf::new();
        for part in file_dir.components() {
            dir.push(part);
            let scope = root.join(&dir).join("crucible.md");
            if scope != root_scope
                && let Some(map) = self.scope(&scope)?
            {
                merge_context(&mut meta, &map);
            }
        }
        if !file.is_empty() {
            let document = root.join(file);
            if document.is_file() {
                let map = read_frontmatter(&document)?;
                if let Some(map) = map {
                    merge_context(&mut meta, &map);
                }
            }
        }
        let vars = meta.remove("vars");
        if let Some(Value::Object(vars)) = vars {
            merge_context(&mut meta, &vars);
        } else if let Some(other) = vars
            && !other.is_null()
        {
            return Err("frontmatter `vars` is no mapping".to_owned());
        }
        Ok(meta)
    }

    fn scope(&mut self, path: &Path) -> Result<Option<Rc<Map<String, Value>>>, String> {
        if let Some(cached) = self.scopes.get(path) {
            return Ok(cached.clone());
        }
        let map = if path.is_file() {
            read_frontmatter(path)?.map(Rc::new)
        } else {
            None
        };
        self.scopes.insert(path.to_path_buf(), map.clone());
        Ok(map)
    }
}

fn read_frontmatter(path: &Path) -> Result<Option<Map<String, Value>>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    frontmatter_values(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// The context a file reads: ancestor scope frontmatter root first, `vars`
/// promoted to names of their own, as the PHP runner's Context::values does.
pub fn context_for(root: &Path, file: &str) -> Result<Map<String, Value>, String> {
    ContextReader::new(root).context(file)
}

/// The environment variables a Rust test process reads for a merged context:
/// `CRUCIBLE_META_<KEY>` per top-level value (strings and scalars as text,
/// lists/maps as JSON), plus the caller's `CRUCIBLE_META_FILE`.
pub fn meta_env(context: &Map<String, Value>) -> Vec<(String, String)> {
    context
        .iter()
        .filter_map(|(key, value)| {
            let suffix: String = key
                .chars()
                .map(|ch| {
                    if ch.is_ascii_alphanumeric() {
                        ch.to_ascii_uppercase()
                    } else {
                        '_'
                    }
                })
                .collect();
            if suffix.is_empty() {
                return None;
            }
            let text = match value {
                Value::String(text) => text.clone(),
                Value::Bool(on) => on.to_string(),
                Value::Number(number) => number.to_string(),
                Value::Null => String::new(),
                other => serde_json::to_string(other).ok()?,
            };
            Some((format!("CRUCIBLE_META_{suffix}"), text))
        })
        .collect()
}

/// One CommonMark code fence in a Markdown document.
pub struct Fence {
    /// The first word of the info string, lowercased.
    pub language: String,
    /// Spaces of opening indent, removed from code lines by the compiler.
    pub indent: usize,
    /// First and one-past-last code line index (0-based lines).
    pub start: usize,
    pub end: usize,
}

/// Every CommonMark code fence in `markdown`, in document order: backticks or
/// tildes, three or more, up to three spaces of indent; a backtick fence's
/// info string holds no backtick; a closing fence uses the same character at
/// least as long. An unclosed fence runs to the end of the document.
pub fn fences(markdown: &str) -> Vec<Fence> {
    let normalized: Cow<'_, str> = if markdown.contains("\r\n") {
        Cow::Owned(markdown.replace("\r\n", "\n"))
    } else {
        Cow::Borrowed(markdown)
    };
    let mut found = Vec::new();
    let mut state: Option<(char, usize, usize, String, usize)> = None;
    let mut total = 0usize;
    for (index, line) in normalized.lines().enumerate() {
        total = index + 1;
        if let Some((ch, len, indent, language, start)) = state.take() {
            if closes_fence(line, ch, len) {
                found.push(Fence {
                    language,
                    indent,
                    start,
                    end: index,
                });
            } else {
                state = Some((ch, len, indent, language, start));
            }
            continue;
        }
        let trimmed = line.trim_start_matches(' ');
        let indent = line.len() - trimmed.len();
        if indent > 3 {
            continue;
        }
        let Some(ch) = trimmed.chars().next() else {
            continue;
        };
        if ch != '`' && ch != '~' {
            continue;
        }
        let len = trimmed.chars().take_while(|c| *c == ch).count();
        if len < 3 {
            continue;
        }
        let info = &trimmed[len..];
        if ch == '`' && info.contains('`') {
            continue;
        }
        let language = info
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        state = Some((ch, len, indent, language, index + 1));
    }
    if let Some((_, _, indent, language, start)) = state {
        found.push(Fence {
            language,
            indent,
            start,
            end: total,
        });
    }
    found
}

fn closes_fence(line: &str, ch: char, len: usize) -> bool {
    let trimmed = line.trim_start_matches(' ');
    let indent = line.len() - trimmed.len();
    if indent > 3 {
        return false;
    }
    let run = trimmed.chars().take_while(|c| *c == ch).count();
    run >= len && trimmed[run..].trim().is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frontmatter_parses_maps_lists_flow_and_scalars() {
        let values = frontmatter_values(
            "---\ncrucible:\n  uses: [Tests\\TestCase]\n  vars:\n    source: src\n    threshold: 3\n    debug: true\n  refs: { ticket: PROJ-1 }\nmeta:\n  owner: team\n---\n# Title\n",
        )
        .unwrap()
        .unwrap();
        assert_eq!(values["uses"], serde_json::json!(["Tests\\TestCase"]));
        assert_eq!(values["vars"]["source"], "src");
        assert_eq!(values["vars"]["threshold"], 3);
        assert_eq!(values["vars"]["debug"], true);
        assert_eq!(values["refs"]["ticket"], "PROJ-1");
        assert_eq!(values["owner"], "team");

        let old = frontmatter_values("---\nuses: [Tests\\TestCase]\n---\n").unwrap_err();
        assert!(old.contains("old flat shape"), "{old}");
        assert!(old.contains("BREAKING-CHANGES.md"), "{old}");
        let bad = frontmatter_values("---\nrelaxed: true\n---\n").unwrap_err();
        assert!(bad.contains("under `meta:`"), "{bad}");
        assert!(frontmatter_values("---\nmeta:\n  refs: {}\n---\n").is_err());
    }

    #[test]
    fn context_merges_root_scopes_and_promotes_vars() {
        let root = std::env::temp_dir().join(format!("crucible-fm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("tests")).unwrap();
        std::fs::write(
            root.join("crucible.md"),
            "---\ncrucible:\n  vars:\n    source: root\n  refs:\n    a: one\nmeta:\n  owner: root\n---\n",
        )
        .unwrap();
        std::fs::write(
            root.join("tests/crucible.md"),
            "---\ncrucible:\n  vars:\n    source: tests\n    threshold: 2\n  refs:\n    ticket: PROJ-1\n---\n",
        )
        .unwrap();
        let context = context_for(&root, "tests/A.test.mjs").unwrap();
        assert_eq!(context["owner"], "root");
        assert_eq!(context["source"], "tests");
        assert_eq!(context["threshold"], 2);
        assert_eq!(context["refs"]["a"], "one");
        assert_eq!(context["refs"]["ticket"], "PROJ-1");
        let env = meta_env(&context);
        assert!(env.contains(&("CRUCIBLE_META_SOURCE".to_owned(), "tests".to_owned())));
        assert!(env.contains(&("CRUCIBLE_META_THRESHOLD".to_owned(), "2".to_owned())));
        assert!(
            env.iter()
                .any(|(key, value)| key == "CRUCIBLE_META_REFS" && value.contains("PROJ-1"))
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn legacy_declaration_keys_are_found_in_frontmatter_and_json_fences() {
        let root = std::env::temp_dir().join(format!("crucible-legacy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("crucible.md"),
            "---\nbootstrap: vendor/autoload.php\nsource: [app]\njs: {}\nvars:\n  mode: test\n---\n\n```json\n{\"declare\": [\"phpunit\"], \"checks\": {}}\n```\n",
        )
        .unwrap();
        assert_eq!(
            vec![
                "bootstrap".to_owned(),
                "checks".to_owned(),
                "declare".to_owned(),
                "js".to_owned(),
                "source".to_owned(),
            ],
            legacy_declaration_keys(&root)
        );
        std::fs::write(root.join("crucible.md"), "---\nvars:\n  source: app\n---\n").unwrap();
        assert!(legacy_declaration_keys(&root).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }
}
