//! The normalized run configuration for read-only tooling (`cargo-crucible
//! config` and the MCP `crucible_config` tool): parsed from `crucible.toml`
//! with the same defaults the JavaScript worker applies. Workers read the
//! TOML directly; this document is derived output, not user config.

use serde_json::{Value, json};

use crate::cache;
use crate::declared::{Declared, JsTest};

pub const SCHEMA: u64 = 2;

/// The normalized JS test options of a run, as JSON.
pub fn value(declared: &Declared) -> Value {
    let defaults = JsTest::default();
    let js = declared.js.as_ref();
    let test = js.map(|js| &js.test).unwrap_or(&defaults);
    let runners: serde_json::Map<String, Value> = js
        .map(|js| {
            js.runners
                .iter()
                .map(|(name, runner)| {
                    (
                        name.clone(),
                        json!({"script": runner.script, "node": runner.node}),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    json!({
        "schema": SCHEMA,
        "scan": {
            "php": declared.scan.php,
            "js": declared.scan.js,
        },
        "js": {
            "runner": js.map(|js| js.runner.clone()).unwrap_or_else(|| "built-in".to_owned()),
            "runners": runners,
            "setupFiles": test.setup_files,
            "globals": test.globals,
            "testTimeout": test.test_timeout,
            "hookTimeout": test.hook_timeout,
            "environment": test.environment,
            "include": test.include,
            "exclude": test.exclude,
            "alias": test.alias,
            "define": test.define,
            "clearMocks": test.clear_mocks,
            "resetMocks": test.reset_mocks,
            "restoreMocks": test.restore_mocks,
            "unstubGlobals": test.unstub_globals,
            "viteConfig": test.vite_config,
        }
    })
}

/// The normalized configuration with its fingerprint, for read-only serving.
pub fn document(declared: &Declared) -> Value {
    let mut document = value(declared);
    let canonical = serde_json::to_string(&document).unwrap_or_default();
    let fingerprint = cache::sha256::hex(canonical.as_bytes());
    document
        .as_object_mut()
        .expect("the run config is an object")
        .insert("fingerprint".to_owned(), Value::String(fingerprint));
    document
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::declared::{Js, JsRunner};

    fn declared() -> Declared {
        Declared {
            js: Some(Js {
                runner: "tools".to_owned(),
                runners: BTreeMap::from([(
                    "tools".to_owned(),
                    JsRunner {
                        script: "scripts/runner.mjs".to_owned(),
                        node: None,
                    },
                )]),
                node: None,
                test: JsTest {
                    setup_files: vec!["tests/setup.mjs".to_owned()],
                    globals: true,
                    test_timeout: 120,
                    environment: "jsdom".to_owned(),
                    alias: BTreeMap::from([("@".to_owned(), "./src".to_owned())]),
                    define: BTreeMap::from([("__V__".to_owned(), "\"1\"".to_owned())]),
                    clear_mocks: true,
                    ..JsTest::default()
                },
            }),
            ..Declared::default()
        }
    }

    #[test]
    fn defaults_and_opt_ins_are_normalized_once() {
        let defaults = value(&Declared::default());
        assert_eq!(defaults["schema"], 2);
        assert_eq!(defaults["js"]["runner"], "built-in");
        assert_eq!(defaults["js"]["runners"], json!({}));
        assert_eq!(defaults["js"]["setupFiles"], json!([]));
        assert_eq!(defaults["js"]["globals"], false);
        assert_eq!(defaults["js"]["testTimeout"], 5000);
        assert_eq!(defaults["js"]["hookTimeout"], 5000);
        assert_eq!(defaults["js"]["environment"], "node");
        assert_eq!(defaults["js"]["include"], Value::Null);
        assert_eq!(defaults["js"]["exclude"], json!([]));
        assert_eq!(defaults["js"]["clearMocks"], false);

        let config = value(&declared());
        assert_eq!(config["js"]["runner"], "tools");
        assert_eq!(
            config["js"]["runners"]["tools"]["script"],
            "scripts/runner.mjs"
        );
        assert_eq!(config["js"]["setupFiles"], json!(["tests/setup.mjs"]));
        assert_eq!(config["js"]["globals"], true);
        assert_eq!(config["js"]["testTimeout"], 120);
        assert_eq!(config["js"]["environment"], "jsdom");
        assert_eq!(config["js"]["alias"]["@"], "./src");
        assert_eq!(config["js"]["define"]["__V__"], "\"1\"");
        assert_eq!(config["js"]["clearMocks"], true);
        assert_eq!(config["js"]["resetMocks"], false);
    }
}
