//! The one project configuration file, `crucible.toml`, shared by every side.
//!
//! Search order: `--config FILE` (relative to the root unless absolute; must
//! exist), then `<root>/crucible.toml`, then `<root>/tests/crucible.toml`.
//! The file is parsed once as one TOML table and checked against
//! `crates/rules/schema/config.schema.json`; each side then reads its own
//! table (`[php]`, `[js]`, `[rust]`) and refuses keys it does not know. No
//! side has its own TOML reader.

use std::path::{Path, PathBuf};

use serde_json::Value;

pub const FILE: &str = "crucible.toml";
pub const TESTS_FILE: &str = "tests/crucible.toml";

/// The configuration file for `root`: `explicit` when given (and it must
/// exist), else `crucible.toml`, else `tests/crucible.toml`, else none.
pub fn find(root: &Path, explicit: Option<&Path>) -> Result<Option<PathBuf>, String> {
    match explicit {
        Some(path) => {
            let path = if path.is_absolute() {
                path.to_path_buf()
            } else {
                root.join(path)
            };
            if !path.is_file() {
                return Err(format!("config file {} does not exist", path.display()));
            }
            Ok(Some(path))
        }
        None => {
            let root_file = root.join(FILE);
            let tests_file = root.join(TESTS_FILE);
            if root_file.is_file() {
                Ok(Some(root_file))
            } else if tests_file.is_file() {
                Ok(Some(tests_file))
            } else {
                Ok(None)
            }
        }
    }
}

/// The old top-level keys of the pre-namespace shape, with where each moved.
pub fn legacy_hint(value: &Value) -> Option<String> {
    let Value::Object(fields) = value else {
        return None;
    };
    let mut hints = Vec::new();
    for key in fields.keys() {
        let hint = match key.as_str() {
            "bootstrap" | "declare" | "source" | "ini" | "environment" | "coverage" | "impact"
            | "browser" => format!("`{key}` moved under `[php]`"),
            "compat" => "`[compat]` was replaced by `[scan]` with php/js glob patterns".to_owned(),
            "laravel" | "runners" => format!("`{key}` moved under `[rust]`"),
            "typeTests" => "`typeTests` was removed; `types` fences self-select".to_owned(),
            "vitest" => "`vitest` was removed; declare `[js]`".to_owned(),
            _ => continue,
        };
        hints.push(hint);
    }
    if hints.is_empty() {
        None
    } else {
        Some(format!(
            "crucible.toml uses the old configuration shape: {} — see BREAKING-CHANGES.md",
            hints.join("; ")
        ))
    }
}

/// Read one TOML configuration file as one JSON object and check it against
/// the shipped config schema.
pub fn read_path(path: &Path) -> Result<Value, String> {
    let value = read_raw(path)?;
    if let Some(hint) = legacy_hint(&value) {
        return Err(format!("{}: {hint}", path.display()));
    }
    crate::schema::validate_config(&value).map_err(|why| {
        format!(
            "{} does not match the Crucible config schema: {why} — see BREAKING-CHANGES.md",
            path.display()
        )
    })?;
    Ok(value)
}

/// Parse one TOML configuration file without checking the schema, for a side
/// that parses the shape itself first and gives the more specific error.
pub fn read_raw(path: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("could not read {}: {e}", path.display()))?;
    let value: Value =
        toml::from_str(&text).map_err(|e| format!("{} is not valid TOML: {e}", path.display()))?;
    if !value.is_object() {
        return Err(format!("{} must be a TOML table", path.display()));
    }
    Ok(value)
}

/// The project configuration for `root`, or none when there is no file.
pub fn load(root: &Path, explicit: Option<&Path>) -> Result<Option<Value>, String> {
    match find(root, explicit)? {
        Some(path) => read_path(&path).map(Some),
        None => Ok(None),
    }
}

/// The project configuration without schema validation yet, or none.
pub fn load_raw(root: &Path, explicit: Option<&Path>) -> Result<Option<Value>, String> {
    match find(root, explicit)? {
        Some(path) => read_raw(&path).map(Some),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(test: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "crucible-config-rules-{test}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn root_then_tests_then_explicit() {
        let root = root("order");
        std::fs::create_dir_all(root.join("tests")).unwrap();
        std::fs::write(root.join(TESTS_FILE), "[php]\nsource = [\"tests\"]\n").unwrap();
        assert_eq!(Some(root.join(TESTS_FILE)), find(&root, None).unwrap());

        std::fs::write(root.join(FILE), "[php]\nsource = [\"app\"]\n").unwrap();
        assert_eq!(Some(root.join(FILE)), find(&root, None).unwrap());

        std::fs::write(root.join("ci.toml"), "[php]\nsource = [\"ci\"]\n").unwrap();
        let explicit = find(&root, Some(Path::new("ci.toml"))).unwrap();
        assert_eq!(Some(root.join("ci.toml")), explicit);
        let error = find(&root, Some(Path::new("missing.toml"))).unwrap_err();
        assert!(error.contains("does not exist"), "{error}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn invalid_and_non_table_files_are_refused() {
        let root = root("errors");
        std::fs::write(root.join("bad.toml"), "source = [app\n").unwrap();
        let error = read_path(&root.join("bad.toml")).unwrap_err();
        assert!(error.contains("not valid TOML"), "{error}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn no_file_loads_none() {
        let root = root("none");
        assert!(load(&root, None).unwrap().is_none());
        let _ = std::fs::remove_dir_all(&root);
    }
}
