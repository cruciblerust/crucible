//! The cache in Crucible's published formats: `manifest.json` lists each
//! artifact with its format's version and its hash, and a cache another
//! writer left is removed before a run reads it, as the manifest lists it.

use std::path::PathBuf;
use std::process::Command;

mod common;
use common::{crucible, said};

fn project(test: &str) -> PathBuf {
    let root = common::root("cache", test, &["app", "tests"]);
    std::fs::write(
        root.join("app/Size.php"),
        "<?php\n\ndeclare(strict_types=1);\n\nnamespace App;\n\nfinal class Size\n{\n    public static function of(string $text): int\n    {\n        return strlen($text);\n    }\n}\n",
    )
    .unwrap();
    std::fs::write(
        root.join("boot.php"),
        "<?php\n\nspl_autoload_register(static function (string $class): void {\n    if ($class === 'App\\Size') {\n        require __DIR__ . '/app/Size.php';\n    }\n});\n",
    )
    .unwrap();
    std::fs::write(root.join("tests/Size.crucible.md"), "# Size\n\n```php\nit('counts', function (): void { expect(App\\Size::of('abc'))->toBe(3); });\n```\n").unwrap();
    std::fs::write(
        root.join("crucible.md"),
        "```json\n{\"bootstrap\": \"boot.php\", \"source\": [\"app\"]}\n```\n",
    )
    .unwrap();
    root
}

#[test]
fn an_artifact_written_is_listed_in_the_manifest_with_its_version_and_hash() {
    let root = project("manifest");
    let output = crucible(&root, &["--observe-types"]);
    let cache = root.join(".crucible.cache");
    let manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(cache.join("manifest.json")).unwrap())
            .unwrap();
    // PHP's SHA-256, a second opinion on every system CI runs.
    let shasum = Command::new("php")
        .arg("-r")
        .arg("echo hash_file('sha256', $argv[1]);")
        .arg(cache.join("observed-types.json"))
        .output()
        .unwrap();
    let partials: Vec<String> = std::fs::read_dir(&cache)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    std::fs::remove_dir_all(&root).unwrap();

    assert_eq!(Some(0), output.status.code(), "{}", said(&output));
    assert_eq!(manifest["version"], 1);
    assert_eq!(
        manifest["crucible"],
        concat!("cargo-crucible ", env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(manifest["artifacts"]["observed-types.json"]["version"], 1);
    let hash = String::from_utf8_lossy(&shasum.stdout)
        .split_whitespace()
        .next()
        .unwrap()
        .to_owned();
    assert_eq!(
        manifest["artifacts"]["observed-types.json"]["sha256"],
        hash.as_str()
    );
    // Only what is there is listed, and nothing is left half written.
    assert_eq!(
        manifest["artifacts"].as_object().unwrap().len(),
        1,
        "{manifest}"
    );
    assert!(
        !partials.iter().any(|name| name.ends_with(".partial")),
        "{partials:?}"
    );
}

#[test]
fn a_cache_another_writer_left_is_removed_as_its_manifest_lists_it() {
    let root = project("foreign");
    let cache = root.join(".crucible.cache");
    std::fs::create_dir_all(&cache).unwrap();
    std::fs::write(
        cache.join("coverage-map.json"),
        r#"{"version": 2, "edges": {"tests/Size.crucible.md": ["app/Size.php"]}, "hashes": {}}"#,
    )
    .unwrap();
    std::fs::write(cache.join("notes.txt"), "not listed").unwrap();
    std::fs::write(
        cache.join("manifest.json"),
        r#"{"version": 1, "crucible": "crucible 0.0.1", "artifacts": {"coverage-map.json": {"version": 2, "sha256": "x"}}}"#,
    )
    .unwrap();
    let output = crucible(&root, &[]);
    let map = cache.join("coverage-map.json").exists();
    let manifest = cache.join("manifest.json").exists();
    let notes = cache.join("notes.txt").exists();
    std::fs::remove_dir_all(&root).unwrap();
    let said = said(&output);

    assert!(said.contains("crucible: the cache was written by crucible 0.0.1: its 1 artifacts are removed, not vouched for"), "{said}");
    assert!(!map && !manifest, "{said}");
    assert!(notes, "a file the manifest does not list is not touched");
    assert_eq!(Some(0), output.status.code(), "{said}");
}

#[test]
fn a_manifest_of_an_unknown_version_is_read_as_none() {
    let root = project("unknown");
    let cache = root.join(".crucible.cache");
    std::fs::create_dir_all(&cache).unwrap();
    std::fs::write(cache.join("coverage-map.json"), "{}").unwrap();
    std::fs::write(
        cache.join("manifest.json"),
        r#"{"version": 9, "crucible": "elsewhere", "artifacts": {"coverage-map.json": {}}}"#,
    )
    .unwrap();
    let output = crucible(&root, &[]);
    let map = cache.join("coverage-map.json").exists();
    std::fs::remove_dir_all(&root).unwrap();

    assert!(map, "{}", said(&output));
    assert!(
        !said(&output).contains("the cache was written by"),
        "{}",
        said(&output)
    );
}
