//! Run-scoped shared memoization and frontmatter fixtures across parallel PHP workers.
#![cfg(unix)]

mod common;
use common::{crucible, said, says};

#[test]
fn memo_and_fixtures_compute_once_across_parallel_workers() {
    let root = common::root("memo", "shared", &["tests"]);
    let fixture_count = root.join("fixture-count");
    let memo_count = root.join("memo-count");
    let null_count = root.join("null-count");
    let fixture_path = fixture_count.display().to_string();
    std::fs::write(
        root.join("tests/crucible.md"),
        format!(
            "---\ncrucible:\n  fixtures:\n    shared:\n      command: [sh, -c, \"printf x >> {fixture_path}; printf value\"]\n    config:\n      value: {{ ticket: PROJ-1 }}\n---\n\n# Scope\n"
        ),
    )
    .unwrap();
    let memo_path = format!("'{}'", memo_count.display());
    let null_path = format!("'{}'", null_count.display());
    for name in ["A", "B"] {
        std::fs::write(
            root.join(format!("tests/{name}.crucible.md")),
            format!(
                r#"# {name}

```php
it('reads the shared fixture', function (): void {{
    expect(fixture('shared'))->toBe('value');
    expect(fixture('config'))->toBe(['ticket' => 'PROJ-1']);
}});

it('computes a memo once', function (): void {{
    $value = memo('answer', function (): int {{
        file_put_contents({memo_path}, 'x', FILE_APPEND);
        return 42;
    }});
    expect($value)->toBe(42);
    $empty = memo('empty', function () {{
        file_put_contents({null_path}, 'x', FILE_APPEND);
        return null;
    }});
    expect($empty)->toBe(null);
}});
```
"#
            ),
        )
        .unwrap();
    }
    let output = crucible(&root, &["--jobs", "2"]);
    let said = said(&output);
    let fixture_runs = std::fs::read_to_string(&fixture_count).unwrap_or_default();
    let memo_runs = std::fs::read_to_string(&memo_count).unwrap_or_default();
    let null_runs = std::fs::read_to_string(&null_count).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&root);
    says(&said, &["4 tests in 2 files", "4 pass"]);
    assert_eq!(Some(0), output.status.code(), "{said}");
    assert_eq!("x", fixture_runs, "fixture command ran more than once");
    assert_eq!("x", memo_runs, "memo closure ran more than once");
    assert_eq!("x", null_runs, "null memo closure ran more than once");
}

#[test]
fn capabilities_are_machine_readable() {
    let root = common::root("memo", "caps", &["tests"]);
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_cargo-crucible"))
        .arg("--root")
        .arg(&root)
        .arg("--capabilities")
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&root);
    let text = String::from_utf8_lossy(&output.stdout);
    let caps: serde_json::Value = serde_json::from_str(&text).expect("json");
    assert_eq!(Some(0), output.status.code(), "{text}");
    assert_eq!(caps["name"], "cargo-crucible");
    assert_eq!(caps["selection"]["tags"], true);
    assert_eq!(caps["checks"]["gate"], true);
    assert!(
        caps["formats"]
            .as_array()
            .is_some_and(|f| f.iter().any(|v| v == "json"))
    );
}
