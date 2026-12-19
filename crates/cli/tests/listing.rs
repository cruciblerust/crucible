//! Test listing and `path:line` selection on the PHP side.
mod common;
use common::{crucible, said, says};

fn project(test: &str) -> std::path::PathBuf {
    let root = common::root("listing", test, &["tests"]);
    std::fs::write(
        root.join("tests/Cart.crucible.md"),
        r#"---
crucible:
  tags: [shop]
  refs:
    ticket: PROJ-1
  cells:
    discounts:
      tags: [billing]
      refs:
        ticket: PROJ-2
---
# Cart

## Totals

```php
it('adds', function (): void { expect(1 + 1)->toBe(2); });
```

## Discounts

```php
it('applies', function (): void { expect(2 - 1)->toBe(1); });
```
"#,
    )
    .unwrap();
    root
}

#[test]
fn list_tests_json_and_plain_listings_describe_selected_tests() {
    let root = project("json");
    let output = crucible(&root, &["--list-tests-json"]);
    let text = said(&output);
    assert_eq!(Some(0), output.status.code(), "{text}");
    let doc: serde_json::Value = serde_json::from_str(&text).expect("json listing");
    assert_eq!(doc["version"], 1);
    let tests = doc["tests"].as_array().unwrap();
    assert_eq!(2, tests.len());
    let applies = &tests[1];
    assert_eq!(
        "tests/Cart.crucible.md#discounts::it applies",
        applies["id"]
    );
    assert_eq!("tests/Cart.crucible.md", applies["file"]);
    assert_eq!("discounts", applies["anchor"]);
    assert_eq!("it applies", applies["name"]);
    assert_eq!(23, applies["line"]);
    assert_eq!(serde_json::json!(["billing"]), applies["tags"]);
    assert_eq!("PROJ-2", applies["refs"]["ticket"]);

    let output = crucible(&root, &["--list-tests"]);
    let ids = said(&output);
    assert_eq!(
        "tests/Cart.crucible.md#totals::it adds\ntests/Cart.crucible.md#discounts::it applies\n",
        ids
    );
    let output = crucible(&root, &["--list-test-files"]);
    assert_eq!("tests/Cart.crucible.md\n", said(&output));

    let output = crucible(&root, &["--list-tests-json", "--tag", "billing"]);
    let filtered: serde_json::Value = serde_json::from_str(&said(&output)).unwrap();
    assert_eq!(1, filtered["tests"].as_array().unwrap().len());
    assert_eq!("it applies", filtered["tests"][0]["name"]);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn path_with_line_runs_only_the_test_at_or_above_it() {
    let root = project("line");
    let events = root.join("events.jsonl");
    let output = crucible(
        &root,
        &[
            "tests/Cart.crucible.md:23",
            "--events",
            events.to_str().unwrap(),
        ],
    );
    let first_said = said(&output);
    let stream = std::fs::read_to_string(&events).unwrap();
    std::fs::remove_dir_all(&root).unwrap();
    says(&first_said, &["1 tests in 1 files", "1 pass"]);
    assert_eq!(Some(0), output.status.code(), "{first_said}");
    assert!(
        stream.contains("tests/Cart.crucible.md#discounts::it applies"),
        "{stream}"
    );
    assert!(!stream.contains("it adds"), "{stream}");

    let root = project("above");
    let output = crucible(&root, &["tests/Cart.crucible.md:2"]);
    let second_said = said(&output);
    std::fs::remove_dir_all(&root).unwrap();
    assert!(
        second_said.contains("above the first test"),
        "{second_said}"
    );
    assert_eq!(Some(1), output.status.code(), "{second_said}");
}
