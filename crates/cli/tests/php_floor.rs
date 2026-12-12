//! A `php` older than the PHP side's floor refuses the run by name, before
//! any test file runs (D-077).
//!
//! Unix only: the old PHP is a shell script that says it is 8.3.37.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;

mod common;
use common::{crucible, said};

#[test]
fn a_php_older_than_the_floor_refuses_the_run() {
    let root = common::root("floor", "old", &["tests"]);
    std::fs::write(
        root.join("tests/A.crucible.md"),
        "# A\n\n```php\nit('runs', fn () => expect(1)->toBe(1));\n```\n",
    )
    .unwrap();
    let php = root.join("php83");
    std::fs::write(&php, "#!/bin/sh\necho '80337 8.3.37'\n").unwrap();
    std::fs::set_permissions(&php, std::fs::Permissions::from_mode(0o755)).unwrap();

    let output = crucible(&root, &["--php", php.to_str().unwrap()]);
    std::fs::remove_dir_all(&root).unwrap();
    let said = said(&output);

    assert_eq!(Some(2), output.status.code(), "{said}");
    assert!(
        said.contains("the PHP side runs on PHP 8.4 or newer, and ")
            && said.contains(" is PHP 8.3.37"),
        "{said}"
    );
    assert!(!said.contains("1 tests"), "{said}");
}
