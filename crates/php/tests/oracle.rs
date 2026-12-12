//! The declared PHPUnit names under the real packages that call them: an
//! installed Laravel and Hallmark, never a copy. `CRUCIBLE_ORACLE` names a
//! project whose `vendor/` holds `laravel/framework` and `hallmark/hallmark`;
//! without it the test is ignored by name, and `cargo test -- --ignored` runs
//! it once one is set.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crucible_events::Frame;
use crucible_php::{Asked, Declarations, Runner};

const FILE: &str = "tests/Packages.crucible.md";

#[test]
#[ignore = "needs CRUCIBLE_ORACLE: a project with laravel/framework and hallmark/hallmark installed"]
fn the_real_packages_reach_the_declared_names() {
    let oracle = PathBuf::from(
        std::env::var("CRUCIBLE_ORACLE").expect("CRUCIBLE_ORACLE names the oracle project"),
    );
    let autoload = oracle.join("vendor/autoload.php");
    assert!(
        autoload.is_file(),
        "{} is not installed",
        autoload.display()
    );

    let base = std::env::temp_dir().join(format!("crucible-php-oracle-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let runner = Runner::install(&base).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/oracle");
    let output = runner
        .command(
            "php",
            &root,
            Some(&autoload),
            &Declarations {
                names: &["phpunit"],
                ..Declarations::default()
            },
            &Asked::default(),
            FILE,
        )
        .output()
        .expect("php runs: the runner needs it on PATH");
    std::fs::remove_dir_all(&base).unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(Some(0), output.status.code(), "{stderr}");
    let finished: BTreeMap<String, (String, String)> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| Frame::parse(line).unwrap_or_else(|e| panic!("{e}\nstderr: {stderr}")))
        .filter(|frame| frame.event == "test:finish")
        .map(|frame| {
            let id = frame.payload["id"]
                .as_str()
                .unwrap()
                .strip_prefix(&format!("{FILE}::"))
                .unwrap()
                .to_owned();
            let outcome = frame.payload["outcome"].as_str().unwrap().to_owned();
            let message = frame
                .payload
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_owned();
            (id, (outcome, message))
        })
        .collect();

    let expected: BTreeMap<String, (String, String)> = [
        ("it holds Laravel's array subset", "pass", ""),
        ("it fails Laravel's array subset with its comparison", "fail", "This does not hold: an array has the subset [\"a\" => 2]."),
        ("it holds Laravel's constraint", "pass", ""),
        ("it fails Laravel's constraint with its description", "fail", "This does not hold: 'a b c' contains \"a\" in specified order."),
        ("it turns Laravel's constraint around", "pass", ""),
        (
            "it fails a response through Laravel's rewritten message",
            "fail",
            "Expected response status code [200] but received 404.\nExpected that 404 is identical to 200.",
        ),
        (
            "it fails Hallmark's constraint with what it adds",
            "fail",
            "This does not hold: the code under test logged an ERROR record.\nNothing was logged.",
        ),
    ]
    .into_iter()
    .map(|(id, outcome, message)| (id.to_owned(), (outcome.to_owned(), message.to_owned())))
    .collect();
    assert_eq!(expected, finished);
}
