//! The JSON Schemas that bind Crucible's configuration and frontmatter, and a
//! small dependency-free validator for the subset of JSON Schema they use.
//!
//! The schemas are shipped with the crate and published with the site:
//! `crates/rules/schema/config.schema.json` and `frontmatter.schema.json`.
//! Every `crucible.toml` and every Markdown frontmatter is checked against
//! them at run time, not only described by them: a key or type the schema
//! refuses refuses the run. Side-specific parsers still give the more
//! specific errors for values the schema lets through (a check naming two
//! tools, a named runner that does not exist, a bootstrap file that is not
//! there).

use std::sync::LazyLock;

use serde_json::Value;

pub const CONFIG_SCHEMA: &str = include_str!("../schema/config.schema.json");
pub const FRONTMATTER_SCHEMA: &str = include_str!("../schema/frontmatter.schema.json");

static CONFIG: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(CONFIG_SCHEMA).expect("crates/rules/schema/config.schema.json parses")
});
static FRONTMATTER: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(FRONTMATTER_SCHEMA)
        .expect("crates/rules/schema/frontmatter.schema.json parses")
});

/// The parsed config schema.
pub fn config() -> &'static Value {
    &CONFIG
}

/// The parsed frontmatter schema.
pub fn frontmatter() -> &'static Value {
    &FRONTMATTER
}

/// Check a parsed `crucible.toml` value against the config schema.
pub fn validate_config(value: &Value) -> Result<(), String> {
    validate(&CONFIG, value)
}

/// Check a parsed YAML frontmatter mapping against the frontmatter schema.
pub fn validate_frontmatter(value: &Value) -> Result<(), String> {
    validate(&FRONTMATTER, value)
}

/// Check `value` against `schema`, returning the first failure with its path.
pub fn validate(schema: &Value, value: &Value) -> Result<(), String> {
    check(schema, value, "", schema, 0)
}

const MAX_DEPTH: usize = 64;

fn check(
    schema: &Value,
    value: &Value,
    path: &str,
    root: &Value,
    depth: usize,
) -> Result<(), String> {
    if depth > MAX_DEPTH {
        return Err(at(path, "schema is nested too deeply"));
    }
    let Value::Object(keywords) = schema else {
        return Ok(());
    };

    if let Some(reference) = keywords.get("$ref").and_then(Value::as_str) {
        let target = resolve(reference, root)
            .ok_or_else(|| at(path, format!("unknown schema reference `{reference}`")))?;
        check(target, value, path, root, depth + 1)?;
    }

    if let Some(kind) = keywords.get("type") {
        let matches = match kind {
            Value::String(kind) => matches_type(kind, value),
            Value::Array(kinds) => kinds
                .iter()
                .filter_map(Value::as_str)
                .any(|kind| matches_type(kind, value)),
            _ => true,
        };
        if !matches {
            return Err(at(
                path,
                format!("expected {}, got {}", type_names(kind), type_name(value)),
            ));
        }
    }

    if let Some(expected) = keywords.get("const")
        && value != expected
    {
        return Err(at(path, format!("expected exactly {expected}")));
    }

    if let Some(Value::Array(allowed)) = keywords.get("enum")
        && !allowed.contains(value)
    {
        let words: Vec<String> = allowed.iter().map(Value::to_string).collect();
        return Err(at(
            path,
            format!("expected one of {}, got {value}", words.join(", ")),
        ));
    }

    if let Some(Value::Array(branches)) = keywords.get("allOf") {
        for branch in branches {
            check(branch, value, path, root, depth + 1)?;
        }
    }

    for keyword in ["anyOf", "oneOf"] {
        if let Some(Value::Array(branches)) = keywords.get(keyword) {
            let errors: Vec<String> = branches
                .iter()
                .filter_map(|branch| check(branch, value, path, root, depth + 1).err())
                .collect();
            let matched = branches.len() - errors.len();
            let ok = if keyword == "oneOf" {
                matched == 1
            } else {
                matched >= 1
            };
            if !ok {
                return Err(at(
                    path,
                    format!("does not match any allowed shape ({})", errors.join("; ")),
                ));
            }
        }
    }

    if let Some(not) = keywords.get("not")
        && check(not, value, path, root, depth + 1).is_ok()
    {
        return Err(at(path, "is not allowed"));
    }

    match value {
        Value::String(text) => {
            if let Some(min) = keywords.get("minLength").and_then(Value::as_u64)
                && (text.chars().count() as u64) < min
            {
                return Err(at(path, format!("must have at least {min} character(s)")));
            }
            if let Some(max) = keywords.get("maxLength").and_then(Value::as_u64)
                && (text.chars().count() as u64) > max
            {
                return Err(at(path, format!("must have at most {max} character(s)")));
            }
        }
        Value::Array(items) => {
            if let Some(min) = keywords.get("minItems").and_then(Value::as_u64)
                && (items.len() as u64) < min
            {
                return Err(at(path, format!("must have at least {min} item(s)")));
            }
            if let Some(max) = keywords.get("maxItems").and_then(Value::as_u64)
                && (items.len() as u64) > max
            {
                return Err(at(path, format!("must have at most {max} item(s)")));
            }
            if let Some(item_schema) = keywords.get("items") {
                for (index, item) in items.iter().enumerate() {
                    let child = child_path(path, &format!("[{index}]"));
                    check(item_schema, item, &child, root, depth + 1)?;
                }
            }
        }
        Value::Number(number) => {
            if let Some(min) = keywords.get("minimum").and_then(Value::as_f64)
                && number.as_f64().is_none_or(|n| n < min)
            {
                return Err(at(path, format!("must be at least {min}")));
            }
            if let Some(min) = keywords.get("exclusiveMinimum").and_then(Value::as_f64)
                && number.as_f64().is_none_or(|n| n <= min)
            {
                return Err(at(path, format!("must be greater than {min}")));
            }
            if let Some(max) = keywords.get("maximum").and_then(Value::as_f64)
                && number.as_f64().is_none_or(|n| n > max)
            {
                return Err(at(path, format!("must be at most {max}")));
            }
            if let Some(max) = keywords.get("exclusiveMaximum").and_then(Value::as_f64)
                && number.as_f64().is_none_or(|n| n >= max)
            {
                return Err(at(path, format!("must be less than {max}")));
            }
        }
        Value::Object(object) => {
            if let Some(Value::Array(required)) = keywords.get("required") {
                for key in required.iter().filter_map(Value::as_str) {
                    if !object.contains_key(key) {
                        return Err(at(path, format!("missing required key `{key}`")));
                    }
                }
            }
            if let Some(names) = keywords.get("propertyNames") {
                for key in object.keys() {
                    let child = child_path(path, key);
                    check(names, &Value::String(key.clone()), &child, root, depth + 1)?;
                }
            }
            let properties = keywords.get("properties").and_then(Value::as_object);
            if let Some(properties) = properties {
                for (key, property_schema) in properties {
                    if let Some(given) = object.get(key) {
                        let child = child_path(path, key);
                        check(property_schema, given, &child, root, depth + 1)?;
                    }
                }
            }
            let additional = keywords.get("additionalProperties");
            for (key, given) in object {
                if properties.is_some_and(|properties| properties.contains_key(key)) {
                    continue;
                }
                match additional {
                    Some(Value::Bool(false)) => {
                        let child = child_path(path, key);
                        return Err(at(&child, format!("unknown key `{key}`")));
                    }
                    Some(Value::Bool(true)) | None => {}
                    Some(extra_schema) => {
                        let child = child_path(path, key);
                        check(extra_schema, given, &child, root, depth + 1)?;
                    }
                }
            }
        }
        _ => {}
    }

    Ok(())
}

fn resolve<'a>(reference: &str, root: &'a Value) -> Option<&'a Value> {
    let pointer = reference.strip_prefix('#')?;
    if pointer.is_empty() {
        return Some(root);
    }
    let pointer = pointer.strip_prefix('/')?;
    let mut current = root;
    for part in pointer.split('/') {
        let part = part.replace("~1", "/").replace("~0", "~");
        current = match current {
            Value::Object(map) => map.get(&part)?,
            Value::Array(items) => items.get(part.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(current)
}

fn matches_type(kind: &str, value: &Value) -> bool {
    match kind {
        "null" => value.is_null(),
        "boolean" => value.is_boolean(),
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "number" => value.is_number(),
        "integer" => {
            value.as_i64().is_some()
                || value.as_u64().is_some()
                || value
                    .as_f64()
                    .is_some_and(|number| number.is_finite() && number.fract() == 0.0)
        }
        _ => true,
    }
}

fn type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(number) if number.as_i64().is_some() || number.as_u64().is_some() => {
            "integer"
        }
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn type_names(kind: &Value) -> String {
    match kind {
        Value::String(kind) => kind.clone(),
        Value::Array(kinds) => {
            let words: Vec<&str> = kinds.iter().filter_map(Value::as_str).collect();
            words.join(" or ")
        }
        _ => "a value".to_owned(),
    }
}

fn child_path(parent: &str, key: &str) -> String {
    if key.starts_with('[') {
        format!("{parent}{key}")
    } else if parent.is_empty() {
        key.to_owned()
    } else {
        format!("{parent}.{key}")
    }
}

fn at(path: &str, message: impl AsRef<str>) -> String {
    if path.is_empty() {
        message.as_ref().to_owned()
    } else {
        format!("{path}: {}", message.as_ref())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn check_config(value: Value) -> Result<(), String> {
        validate_config(&value)
    }

    fn check_frontmatter(value: Value) -> Result<(), String> {
        validate_frontmatter(&value)
    }

    #[test]
    fn the_schemas_parse_and_are_published_with_the_site() {
        assert!(super::config().is_object());
        assert!(super::frontmatter().is_object());
        for (name, text) in [
            ("config.schema.json", CONFIG_SCHEMA),
            ("frontmatter.schema.json", FRONTMATTER_SCHEMA),
        ] {
            let site = format!("{}/../../site/schema/{name}", env!("CARGO_MANIFEST_DIR"));
            assert_eq!(
                text,
                std::fs::read_to_string(&site).unwrap_or_default(),
                "{site} is the shipped schema's copy"
            );
        }
    }

    #[test]
    fn a_config_in_the_current_shape_passes_and_old_or_unknown_keys_fail() {
        let current = json!({
            "cacheDirectory": ".cache",
            "tests": ["tests"],
            "scan": {"php": ["src/**/*.php"], "js": ["**/*.test.mjs"]},
            "php": {
                "bootstrap": "vendor/autoload.php",
                "declare": ["phpunit"],
                "source": ["app"],
                "ini": {"memory_limit": "1G"},
                "environment": [".env"],
                "coverage": {"App": {"path": "app", "min": 90}},
                "impact": {"resources": ["tests/Browser"]},
                "browser": {"requestHandler": "App\\Handler", "backend": "cdp", "executable": "/usr/bin/chromium", "headed": false, "devtools": false, "endpoint": "ws://127.0.0.1:9222/devtools/browser/test"}
            },
            "js": {
                "runner": "vc-test",
                "runners": {"vc-test": {"script": "scripts/vc-test/cli.mjs"}},
                "node": "node",
                "setupFiles": ["tests/setup.mjs"],
                "globals": true,
                "testTimeout": 5000,
                "hookTimeout": 5000,
                "environment": "node",
                "include": ["tests/**"],
                "exclude": ["tests/fixtures/**"],
                "alias": {"@": "./src"},
                "define": {"__V__": "\"1\""},
                "clearMocks": true,
                "resetMocks": false,
                "restoreMocks": true,
                "unstubGlobals": false,
                "viteConfig": "tests/vite.config.js"
            },
            "rust": {
                "laravel": {"ignore": ["view-missing"]},
                "runners": {"node": {
                    "argv": ["node", "-"],
                    "stdin": true,
                    "format": "junit"
                }}
            },
            "checks": {
                "lint": {"command": ["true"], "timeout": 2.5, "gate": true},
                "stan": {"phpstan": "phpstan.neon"},
                "cpd": {"phpcpd": ["app"], "clones": 0, "preset": "laravel"},
                "rust": {"argv": ["true"], "format": "exit", "changed": true}
            },
            "plugins": {
                "tap": {"kind": "subscriber", "argv": ["tap"], "description": "TAP"}
            }
        });
        assert_eq!(Ok(()), check_config(current));

        for old in [
            json!({"source": ["app"]}),
            json!({"bootstrap": "vendor/autoload.php"}),
            json!({"compat": {"jsFiles": true}}),
            json!({"laravel": {"ignore": []}}),
            json!({"runners": {}}),
            json!({"php": {"unknown": true}}),
            json!({"js": {"runner": 1}}),
            json!({"js": {"testTimeout": 0}}),
            json!({"scan": {"php": true}}),
        ] {
            assert!(check_config(old.clone()).is_err(), "{old}");
        }
    }

    #[test]
    fn frontmatter_namespaces_controls_and_context_and_refuses_reserved_meta_keys() {
        let current = json!({
            "crucible": {
                "uses": ["Tests\\TestCase"],
                "datasets": {"rows": [{"n": 1}]},
                "group": ["fast"],
                "skip": "later",
                "alone": false,
                "tags": ["auth"],
                "refs": {"ticket": "PROJ-1"},
                "vars": {"source": "src"},
                "fixtures": {"admin": {"value": {"id": 1}}},
                "cells": {"totals": {"skip": true, "vars": {"source": "other"}}},
                "cache": false,
                "js_runner": "vc-test"
            },
            "meta": {"owner": "team", "nested": {"any": [1, true]}}
        });
        assert_eq!(Ok(()), check_frontmatter(current));

        for bad in [
            json!({"uses": []}),
            json!({"vars": {"a": 1}}),
            json!({"crucible": {"unknown": true}}),
            json!({"crucible": {"uses": "TestCase"}}),
            json!({"crucible": {"cells": {"x": {"cells": {}}}}}),
            json!({"crucible": {"cache": "no"}}),
            json!({"meta": {"refs": {}}}),
        ] {
            assert!(check_frontmatter(bad.clone()).is_err(), "{bad}");
        }
    }
}
