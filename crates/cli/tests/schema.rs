//! The shipped JSON schemas and the migration writer: `cargo-crucible schema`
//! serves the schema that binds config/frontmatter, and `migrate-config`
//! writes the current namespaced shape.

use std::process::Command;

mod common;
use common::{crucible, said};

fn binary() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cargo-crucible"))
}

#[test]
fn schema_prints_both_bindings_and_refuses_an_unknown_one() {
    let root = common::root("schema", "print", &["tests"]);
    for (kind, marker) in [("config", "\"php\""), ("frontmatter", "\"crucible\"")] {
        let output = binary()
            .args(["schema", kind, "--root"])
            .arg(&root)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        assert_eq!(Some(0), output.status.code(), "{text}");
        assert!(text.contains(marker), "{kind}: {text}");
        assert!(text.contains("\"additionalProperties\""), "{kind}: {text}");
        let _: serde_json::Value = serde_json::from_str(&text).expect("schema is JSON");
    }
    let output = binary()
        .args(["schema", "martian", "--root"])
        .arg(&root)
        .output()
        .unwrap();
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(Some(2), output.status.code());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("known: config, frontmatter"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn migrate_config_writes_the_namespaced_shape_and_named_runner() {
    let root = common::root("schema", "migrate", &["tests", "app", "scripts/vc-test"]);
    std::fs::write(root.join("boot.php"), "<?php\n").unwrap();
    std::fs::write(root.join("composer.json"), "{}\n").unwrap();
    std::fs::write(root.join("scripts/vc-test/cli.mjs"), "export {};\n").unwrap();
    std::fs::write(root.join("tests/a.test.mjs"), "export {};\n").unwrap();
    std::fs::write(
        root.join("phpunit.xml"),
        "<?xml version=\"1.0\"?>\n<phpunit bootstrap=\"boot.php\"><testsuites><testsuite name=\"unit\"><directory>tests</directory></testsuite></testsuites></phpunit>\n",
    )
    .unwrap();
    let migrated = binary()
        .args(["migrate-config", "--root"])
        .arg(&root)
        .output()
        .unwrap();
    let migrated_said = said(&migrated);
    assert_eq!(Some(0), migrated.status.code(), "{migrated_said}");
    let toml: serde_json::Value =
        toml::from_str(&std::fs::read_to_string(root.join("crucible.toml")).unwrap()).unwrap();
    assert_eq!(toml["php"]["bootstrap"], "boot.php");
    assert_eq!(toml["php"]["declare"], serde_json::json!(["phpunit"]));
    assert_eq!(toml["php"]["source"], serde_json::json!(["app"]));
    assert_eq!(toml["tests"], serde_json::json!(["tests"]));
    assert_eq!(toml["js"]["runner"], "vc-test");
    assert_eq!(
        toml["js"]["runners"]["vc-test"]["script"],
        "scripts/vc-test/cli.mjs"
    );
    assert_eq!(
        toml["scan"]["js"],
        serde_json::json!(["**/*.test.*", "**/*.spec.*"])
    );

    let configured = binary()
        .args(["config", "--root"])
        .arg(&root)
        .output()
        .unwrap();
    let configured_said = said(&configured);
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(Some(0), configured.status.code(), "{configured_said}");
    let doc: serde_json::Value = serde_json::from_str(&configured_said).expect("json");
    assert_eq!(doc["schema"], 2);
    assert_eq!(doc["js"]["runner"], "vc-test");
    assert_eq!(
        doc["js"]["runners"]["vc-test"]["script"],
        "scripts/vc-test/cli.mjs"
    );
}

#[test]
fn old_flat_frontmatter_is_refused_with_the_migration_pointer() {
    let root = common::root("schema", "old-frontmatter", &["tests"]);
    std::fs::write(
        root.join("tests/A.crucible.md"),
        "---\nuses: []\nmeta:\n  ok: true\n---\n\n# A\n\n```php\nit('never runs', function (): void { expect(true)->toBeTrue(); });\n```\n",
    )
    .unwrap();
    let output = crucible(&root, &[]);
    let text = said(&output);
    let _ = std::fs::remove_dir_all(&root);
    assert_ne!(Some(0), output.status.code(), "{text}");
    assert!(
        text.contains("frontmatter uses the old flat shape (found `uses`)"),
        "{text}"
    );
    assert!(text.contains("BREAKING-CHANGES.md"), "{text}");
}
