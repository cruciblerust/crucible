//! The YAML frontmatter subset shared by Crucible's sides: Markdown files may
//! open with `---` frontmatter; this parses maps, lists, flow []/{}, scalars,
//! and nothing else, without a YAML dependency. The CLI uses it for run
//! declarations and JS context; the Rust side for `CRUCIBLE_META_*` env.

use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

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

/// The YAML frontmatter of `markdown` as an object, or None when there is none.
pub fn frontmatter_values(markdown: &str) -> Result<Option<Map<String, Value>>, String> {
    let Some(yaml) = frontmatter_block(markdown)? else {
        return Ok(None);
    };
    let value = parse_yaml(&yaml)?;
    match value {
        Value::Object(map) => Ok(Some(map)),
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

/// The context a file reads: ancestor scope frontmatter root first, `vars`
/// promoted to names of their own, as the PHP runner's Context::values does.
pub fn context_for(root: &Path, file: &str) -> Result<Map<String, Value>, String> {
    let mut meta = Map::new();
    let mut paths: Vec<std::path::PathBuf> = Vec::new();
    let root_scope = root.join("crucible.md");
    if root_scope.is_file() {
        paths.push(root_scope);
    }
    let file_dir = Path::new(file).parent().unwrap_or(Path::new(""));
    let mut dir = PathBuf::new();
    for part in file_dir.components() {
        dir.push(part);
        let scope = root.join(&dir).join("crucible.md");
        if scope.is_file() && scope != root.join("crucible.md") {
            paths.push(scope);
        }
    }
    if !file.is_empty() {
        let document = root.join(file);
        if document.is_file() {
            paths.push(document);
        }
    }
    for path in paths {
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        if let Some(map) =
            frontmatter_values(&text).map_err(|e| format!("{}: {e}", path.display()))?
        {
            merge_context(&mut meta, &map);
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
    let normalized = markdown.replace("\r\n", "\n");
    let lines: Vec<&str> = normalized.lines().collect();
    let mut found = Vec::new();
    let mut state: Option<(char, usize, usize, String, usize)> = None;
    for (index, line) in lines.iter().enumerate() {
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
            end: lines.len(),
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
            "---\nuses: [Tests\\TestCase]\nvars:\n  source: src\n  threshold: 3\n  debug: true\nrefs: { ticket: PROJ-1 }\n---\n# Title\n",
        )
        .unwrap()
        .unwrap();
        assert_eq!(values["uses"], serde_json::json!(["Tests\\TestCase"]));
        assert_eq!(values["vars"]["source"], "src");
        assert_eq!(values["vars"]["threshold"], 3);
        assert_eq!(values["vars"]["debug"], true);
        assert_eq!(values["refs"]["ticket"], "PROJ-1");
    }

    #[test]
    fn context_merges_root_scopes_and_promotes_vars() {
        let root = std::env::temp_dir().join(format!("crucible-fm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("tests")).unwrap();
        std::fs::write(
            root.join("crucible.md"),
            "---\nvars:\n  source: root\nrefs:\n  a: one\n---\n",
        )
        .unwrap();
        std::fs::write(
            root.join("tests/crucible.md"),
            "---\nvars:\n  source: tests\n  threshold: 2\nrefs:\n  ticket: PROJ-1\n---\n",
        )
        .unwrap();
        let context = context_for(&root, "tests/A.test.mjs").unwrap();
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
}
