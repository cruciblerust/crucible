//! The crucible binary on a project of the test's own: a wait that names a
//! path sleeps until the path changes, where a wait without one asks again on
//! its own clock.
//!
//! Unix only: the writer is a background shell job, `cmd &`.
#![cfg(unix)]

use std::process::Command;

#[test]
fn a_wait_on_a_path_wakes_when_the_path_changes() {
    let root = std::env::temp_dir().join(format!("crucible-cli-wake-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("tests")).unwrap();
    // Another process renames a record into the box 300 ms after the test
    // starts, as a copy process writes its record. Asked on a clock that
    // doubles from 1 ms to 100 ms, the wait would try about ten times; woken
    // by the change, it tries once before and once or twice after.
    std::fs::write(
        root.join("tests/Wake.crucible.md"),
        "# Wake\n\n```php\n\
         it('wakes on the change', function (): void {\n\
         $box = __DIR__ . '/box';\n\
         mkdir($box);\n\
         $temp = dirname(dirname($box)) . '/box.tmp';\n\
         $write = 'usleep(300000); file_put_contents(' . var_export($temp, true) . ', 1); rename(' . var_export($temp, true) . ', ' . var_export($box . '/record.json', true) . ');';\n\
         exec(PHP_BINARY . ' -r ' . escapeshellarg($write) . ' > /dev/null 2>&1 &');\n\
         $tries = 0;\n\
         expect(function () use ($box, &$tries): bool {\n\
         $tries++;\n\
         return is_file($box . '/record.json');\n\
         })->eventually(5, changes: $box)->toBeTrue();\n\
         expect($tries)->toBeLessThanOrEqual(3);\n\
         });\n\
         ```\n",
    )
    .unwrap();
    let events = root.join("events.ndjson");

    let output = Command::new(env!("CARGO_BIN_EXE_cargo-crucible"))
        .arg("--root")
        .arg(&root)
        .arg("--events")
        .arg(&events)
        .output()
        .unwrap();
    let stream = std::fs::read_to_string(&events).unwrap();
    std::fs::remove_dir_all(&root).unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains(": 1 pass"), "{stdout}");
    assert!(
        stream.contains("\"event\":\"test:watch\"") && stream.contains("\"event\":\"test:wait\""),
        "{stream}"
    );
}
