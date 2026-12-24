//! Result cache and per-file locks on the PHP side.
mod common;
use common::{crucible, said, says};

fn project(test: &str, frontmatter: &str, body: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let root = common::root("result-cache", test, &["tests"]);
    let marker = root.join("marker");
    let _ = std::fs::write(&marker, "");
    let path = marker.display().to_string().replace('\\', "/");
    std::fs::write(
        root.join("tests/Cached.crucible.md"),
        format!(
            "{frontmatter}# Cached\n\n```php\nit('runs the body', function (): void {{\n    {body}\n    file_put_contents('{path}', 'x', FILE_APPEND);\n    expect(1 + 1)->toBe(2);\n}});\n```\n"
        ),
    )
    .unwrap();
    (root, marker)
}

#[test]
fn unchanged_files_are_cached_and_changes_or_no_cache_rerun() {
    let (root, marker) = project("reuse", "", "");
    let output = crucible(&root, &["--jobs", "1"]);
    let first = said(&output);
    says(&first, &["1 tests in 1 files", "1 pass"]);
    assert_eq!(Some(0), output.status.code(), "{first}");
    assert_eq!("x", std::fs::read_to_string(&marker).unwrap());

    let output = crucible(&root, &["--jobs", "1"]);
    let second = said(&output);
    says(&second, &["1 tests in 1 files", "1 cached"]);
    assert!(!second.contains("1 pass"), "{second}");
    assert_eq!(Some(0), output.status.code(), "{second}");
    assert_eq!("x", std::fs::read_to_string(&marker).unwrap());

    let output = crucible(&root, &["--jobs", "1", "--no-cache"]);
    let forced = said(&output);
    says(&forced, &["1 pass"]);
    assert_eq!("xx", std::fs::read_to_string(&marker).unwrap());

    let file = root.join("tests/Cached.crucible.md");
    let mut text = std::fs::read_to_string(&file).unwrap();
    text.push_str("\n<!-- edited -->\n");
    std::fs::write(&file, text).unwrap();
    let output = crucible(&root, &["--jobs", "1"]);
    let changed = said(&output);
    says(&changed, &["1 pass"]);
    assert_eq!("xxx", std::fs::read_to_string(&marker).unwrap());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn changing_a_required_php_source_invalidates_the_cache() {
    let root = common::root("result-cache", "require", &["tests", "src"]);
    let marker = root.join("marker");
    let _ = std::fs::write(&marker, "");
    let path = marker.display().to_string().replace('\\', "/");
    std::fs::write(
        root.join("src/Calc.php"),
        "<?php\nfunction calc(): int { return 2; }\n",
    )
    .unwrap();
    std::fs::write(
        root.join("tests/A.crucible.md"),
        format!(
            "# A\n\n```php\nrequire_once __DIR__ . '/../src/Calc.php';\nit('reads source', function (): void {{\n    file_put_contents('{path}', 'x', FILE_APPEND);\n    expect(calc())->toBe(2);\n}});\n```\n"
        ),
    )
    .unwrap();
    let output = crucible(&root, &["--jobs", "1"]);
    let first = said(&output);
    says(&first, &["1 pass"]);
    assert_eq!("x", std::fs::read_to_string(&marker).unwrap());

    let output = crucible(&root, &["--jobs", "1"]);
    let second = said(&output);
    says(&second, &["1 cached"]);

    std::fs::write(
        root.join("src/Calc.php"),
        "<?php\nfunction calc(): int { return 2; }\n// edited\n",
    )
    .unwrap();
    let output = crucible(&root, &["--jobs", "1"]);
    let third = said(&output);
    says(&third, &["1 pass"]);
    assert_eq!("xx", std::fs::read_to_string(&marker).unwrap());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn frontmatter_cache_false_never_reuses_a_result() {
    let (root, marker) = project("optout", "---\ncrucible:\n  cache: false\n---\n", "");
    for expected in ["x", "xx"] {
        let output = crucible(&root, &["--jobs", "1"]);
        let said = said(&output);
        assert_eq!(Some(0), output.status.code(), "{said}");
        assert_eq!(expected, std::fs::read_to_string(&marker).unwrap());
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_lock_prevents_two_concurrent_runs_from_running_the_same_file() {
    let (root, marker) = project("lock", "", "usleep(300000);");
    let first_root = root.clone();
    let second_root = root.clone();
    let first = std::thread::spawn(move || crucible(&first_root, &["--jobs", "1"]));
    let second = std::thread::spawn(move || crucible(&second_root, &["--jobs", "1"]));
    let first = first.join().unwrap();
    let second = second.join().unwrap();
    let first_said = said(&first);
    let second_said = said(&second);
    let runs = std::fs::read_to_string(&marker).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(Some(0), first.status.code(), "{first_said}");
    assert_eq!(Some(0), second.status.code(), "{second_said}");
    assert_eq!(
        1,
        runs.len(),
        "the body ran more than once: {first_said}\n{second_said}"
    );
    let output = format!("{first_said}\n{second_said}");
    assert!(output.contains("1 pass"), "{output}");
    assert!(output.contains("1 cached"), "{output}");
}

#[test]
fn explain_cache_says_why_a_file_is_stored_reused_or_left_out() {
    let (root, _marker) = project("explain", "", "");
    let said_of = |args: &[&str]| said(&crucible(&root, args));

    let first = said_of(&["--jobs", "1", "--explain-cache"]);
    says(&first, &["Cached.crucible.md: stored"]);
    let second = said_of(&["--jobs", "1", "--explain-cache"]);
    says(
        &second,
        &["Cached.crucible.md: reused, its inputs are unchanged"],
    );
    let off = said_of(&["--jobs", "1", "--explain-cache", "--coverage"]);
    says(&off, &["cache: off for this run: --coverage"]);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_filtered_run_is_cached_under_its_own_filter_and_keeps_its_left_out_count() {
    let root = common::root("result-cache", "filtered", &["tests"]);
    let marker = root.join("marker");
    let path = marker.display().to_string().replace('\\', "/");
    std::fs::write(
        root.join("tests/Two.crucible.md"),
        format!(
            "# Two\n\n```php\nit('alpha', function (): void {{ file_put_contents('{path}', 'x', FILE_APPEND); expect(1)->toBe(1); }});\nit('beta', function (): void {{ file_put_contents('{path}', 'y', FILE_APPEND); expect(1)->toBe(1); }});\n```\n"
        ),
    )
    .unwrap();
    let run = |filter: &str| said(&crucible(&root, &["--jobs", "1", "--filter", filter]));

    says(&run("alpha"), &["1 pass", "1 tests left out by the filter"]);
    let again = run("alpha");
    says(&again, &["1 cached", "1 tests left out by the filter"]);
    assert_eq!("x", std::fs::read_to_string(&marker).unwrap());
    // Another filter is another entry, so it runs; the unfiltered run does too.
    says(&run("beta"), &["1 pass"]);
    assert_eq!("xy", std::fs::read_to_string(&marker).unwrap());
    says(&said(&crucible(&root, &["--jobs", "1"])), &["2 pass"]);
    let _ = std::fs::remove_dir_all(&root);
}
