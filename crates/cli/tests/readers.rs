//! The lib's readers on the PHP side: TeamCity on stdout, the testdox text,
//! page and summary, and the Open Test Reporting log, each from the run's
//! tests as they finish. Without them a run says what it said before.

mod common;
use common::{crucible, said, says};

/// A passing, a failing and a skipped test, the last two in a describe whose
/// name holds `::`, which stays in the test's own name.
const TESTS: &str = "# Cart\n\n```php\n\
it('adds', function (): void { expect(1 + 1)->toBe(2); });\n\
describe('Cart::total', function (): void {\n\
    it('sums', function (): void { expect(1 + 1)->toBe(3); });\n\
    it('rounds', function (): void { expect(1)->toBe(1); })->skip('not now');\n\
});\n```\n";

fn project(test: &str) -> std::path::PathBuf {
    let root = common::root("readers", test, &["tests"]);
    std::fs::write(root.join("tests/Cart.crucible.md"), TESTS).unwrap();
    root
}

#[test]
fn teamcity_names_each_test_in_its_file() {
    let root = project("teamcity");
    let output = crucible(&root, &["--jobs", "1", "--teamcity"]);
    std::fs::remove_dir_all(&root).unwrap();
    let said = said(&output);

    says(
        &said,
        &[
            "##teamcity[testSuiteStarted name='Crucible' flowId='",
            "##teamcity[testSuiteStarted name='tests/Cart.crucible.md' flowId='",
            "##teamcity[testStarted name='it adds' flowId='",
            "##teamcity[testFailed name='Cart::total > it sums' message='failed' details='' duration='0' flowId='",
            "##teamcity[testIgnored name='Cart::total > it rounds' message='skipped' duration='0' flowId='",
            "##teamcity[testSuiteFinished name='Crucible' flowId='",
            // The run's own summary still follows.
            "3 tests in 1 files",
        ],
    );
    assert_eq!(Some(1), output.status.code(), "{said}");
}

#[test]
fn testdox_and_the_otr_log_are_written_where_asked() {
    let root = project("files");
    let output = crucible(
        &root,
        &[
            "--jobs",
            "1",
            "--testdox-text",
            "out/dox.txt",
            "--testdox-html",
            "out/dox.html",
            "--testdox-summary",
            "out/summary.txt",
            "--log-otr",
            "out/otr.xml",
        ],
    );
    let read = |file: &str| std::fs::read_to_string(root.join("out").join(file)).unwrap();
    let (text, html, summary, otr) = (
        read("dox.txt"),
        read("dox.html"),
        read("summary.txt"),
        read("otr.xml"),
    );
    std::fs::remove_dir_all(&root).unwrap();
    let said = said(&output);

    assert!(!said.contains("##teamcity"), "{said}");
    says(
        &text,
        &[
            "tests/Cart.crucible.md",
            " [x] It adds",
            " [ ] Cart::total > it sums",
            " [ ] Cart::total > it rounds",
        ],
    );
    says(&html, &["<html", "Cart::total &gt; it sums"]);
    assert!(!summary.is_empty(), "the summary is empty");
    says(
        &otr,
        &[
            "<e:events",
            "<!-- crucible ",
            "SUCCESSFUL",
            "FAILED",
            "SKIPPED",
        ],
    );
}

#[test]
fn a_file_reader_needs_its_file() {
    let root = project("value");
    let output = crucible(&root, &["--log-otr"]);
    std::fs::remove_dir_all(&root).unwrap();
    let said = said(&output);

    says(&said, &["--log-otr needs a value", "usage: cargo-crucible"]);
    assert_eq!(Some(2), output.status.code(), "{said}");
}
