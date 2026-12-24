//! The runner run by the project's `php` on the fixture suite: every test's
//! id and outcome, and the stream around them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::atomic::{AtomicUsize, Ordering};

use crucible_events::Frame;
use crucible_php::{Asked, Declarations, Runner, discover};

const RUNNER: &str = "tests/Unit/Runner.crucible.md";
const PHPUNIT: &str = "tests/Unit/PhpUnit.crucible.md";
const STEPS: &str = "tests/Unit/Steps.crucible.md";

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixture")
}

/// A folder of the test's own, empty.
fn scratch(test: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!("crucible-php-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    base
}

/// The runner on `file` under `root`, installed in a folder of the test's own.
fn output(test: &str, root: &Path, declared: &[&str], source: &[&str], file: &str) -> Output {
    asked_output(test, root, declared, source, &Asked::default(), file)
}

fn asked_output(
    test: &str,
    root: &Path,
    declared: &[&str],
    source: &[&str],
    asked: &Asked,
    file: &str,
) -> Output {
    let base = scratch(test);
    let runner = Runner::install(&base).unwrap();
    let output = runner
        .command(
            "php",
            root,
            None,
            &Declarations {
                names: declared,
                source,
                ini: &[],
                browser: None,
            },
            asked,
            file,
        )
        .output()
        .expect("php runs: the runner needs it on PATH");
    std::fs::remove_dir_all(&base).unwrap();
    output
}

/// The fixture file run with `--filter` `pattern`.
fn filtered(test: &str, pattern: &str, file: &str) -> Vec<Frame> {
    let asked = Asked {
        filter: Some(pattern),
        ..Asked::default()
    };
    frames(&asked_output(test, &fixture(), &[], &["src"], &asked, file))
}

fn left_out(frames: &[Frame]) -> u64 {
    let finish = frames
        .iter()
        .find(|frame| frame.event == "suite:finish")
        .expect("the suite finished");
    finish.payload["left_out"]
        .as_u64()
        .expect("left_out is a count")
}

fn outcomes(root: &Path, file: &str) -> BTreeMap<String, String> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let name = format!("temp-suite-{}", NEXT.fetch_add(1, Ordering::Relaxed));
    let output = output(&name, root, &[], &[], file);
    let frames = frames(&output);
    finished(&frames, file, "outcome")
        .into_iter()
        .map(|(id, outcome)| (id.to_owned(), outcome.to_owned()))
        .collect()
}

#[test]
fn phpunit_style_doubles_configure_and_verify() {
    let root = scratch("doubles");
    std::fs::create_dir_all(root.join("tests")).unwrap();
    std::fs::write(
        root.join("tests/Doubles.crucible.md"),
        r#"# Doubles

```php
interface Gateway
{
    public function charge(int $amount): bool;
}

it('configures a mock', function (): void {
    $mock = $this->createMock(Gateway::class);
    $mock->expects($this->once())->method('charge')->with(50)->willReturn(true);
    expect($mock->charge(50))->toBeTrue();
});

it('configures a stub', function (): void {
    $stub = $this->createStub(Gateway::class);
    $stub->method('charge')->willReturn(true);
    expect($stub->charge(1))->toBeTrue();
});

it('fails an unmet expectation', function (): void {
    $mock = $this->createMock(Gateway::class);
    $mock->expects($this->once())->method('charge')->willReturn(true);
    expect(1)->toBe(1);
});

it('fails a wrong argument', function (): void {
    $mock = $this->createMock(Gateway::class);
    $mock->expects($this->once())->method('charge')->with(50)->willReturn(true);
    expect($mock->charge(10))->toBeFalse();
});
```
"#,
    )
    .unwrap();
    let outcomes = outcomes(&root, "tests/Doubles.crucible.md");
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(
        outcomes.get("it configures a mock").map(String::as_str),
        Some("pass")
    );
    assert_eq!(
        outcomes.get("it configures a stub").map(String::as_str),
        Some("pass")
    );
    assert_eq!(
        outcomes
            .get("it fails an unmet expectation")
            .map(String::as_str),
        Some("fail")
    );
    assert_eq!(
        outcomes
            .get("it fails a wrong argument")
            .map(String::as_str),
        Some("fail")
    );
}

#[test]
fn more_assertions_matchers_and_snapshots_work() {
    let root = scratch("more-assertions");
    std::fs::create_dir_all(root.join("tests")).unwrap();
    std::fs::write(
        root.join("tests/More.crucible.md"),
        r#"# More

```php
it('asserts broadly', function (): void {
    $this->assertIsString('abc');
    $this->assertIsNotInt('abc');
    $this->assertStringStartsWith('a', 'abc');
    $this->assertStringEndsWith('c', 'abc');
    $this->assertMatchesRegularExpression('/^a.c$/', 'abc');
    $this->assertContainsOnlyString(['a', 'b']);
    $this->assertJson('{"a":1}');
    $this->assertJsonStringEqualsJsonString('{"a":1}', '{"a":1}');
    $this->assertXmlStringEqualsXmlString('<a><b>1</b></a>', '<a><b>1</b></a>');
    $this->assertContainsEquals(['a' => 1], [['a' => '1']]);
    $this->assertObjectHasProperty('x', (object) ['x' => 1]);
});

it('matches broadly', function (): void {
    expect(true)->toBeBool()->toBeTruthy();
    expect([1, 2])->toBeList()->toHaveLength(2)->toContainEqual(2);
    expect('abc')->toBeLowercase()->toBeAlpha();
    expect('a@example.com')->toBeEmail();
    expect('https://example.com')->toBeUrl();
    expect(123)->toBeBetween(100, 200);
    expect(['a' => 1])->toHaveKeys(['a'])->toHaveKey('a');
});

it('snapshots values', function (): void {
    expect(['a' => 1])->toMatchSnapshot('object');
    expect('inline')->toMatchInlineSnapshot('inline');
    $this->assertMatchesSnapshot('asserted', 'asserted');
});

it('harvests kaly helpers', function (): void {
    check(true);
    check('a callback check', function (): void { expect(2 + 2)->toBe(4); });
    expect('abc')->notToBe('xyz')->notToEqual('mno')->notToBeNull();
    expect(['a' => 1])->notToHaveKey('b');
    $value = expect('kept')->value();
    expect($value)->toBe('kept');
});

it('fails a callback check', function (): void {
    check('this fails', function (): void { throw new CheckFailure('not true'); });
});

it('rethrows a skipped control signal through toThrow', function (): void {
    expect(function (): void { throw new \Crucible2\Runner\Skipped('gone'); })->toThrow(Throwable::class);
});

it('refuses toContain on an int even negated', function (): void {
    expect(1)->not->toContain(1);
});
```
"#,
    )
    .unwrap();
    let first = outcomes(&root, "tests/More.crucible.md");
    let second = outcomes(&root, "tests/More.crucible.md");
    assert!(
        root.join("tests/__snapshots__/More.crucible.md.snap")
            .is_file()
    );
    let _ = std::fs::remove_dir_all(&root);
    for run in [first, second] {
        assert_eq!(
            run.get("it asserts broadly").map(String::as_str),
            Some("pass")
        );
        assert_eq!(
            run.get("it matches broadly").map(String::as_str),
            Some("pass")
        );
        assert_eq!(
            run.get("it snapshots values").map(String::as_str),
            Some("pass")
        );
        assert_eq!(
            run.get("it harvests kaly helpers").map(String::as_str),
            Some("pass")
        );
        assert_eq!(
            run.get("it fails a callback check").map(String::as_str),
            Some("fail")
        );
        assert_eq!(
            run.get("it rethrows a skipped control signal through toThrow")
                .map(String::as_str),
            Some("skip")
        );
        assert_eq!(
            run.get("it refuses toContain on an int even negated")
                .map(String::as_str),
            Some("fail")
        );
    }
}

#[test]
fn mockery_facade_uses_the_double_runtime() {
    let root = scratch("mockery");
    std::fs::create_dir_all(root.join("tests")).unwrap();
    std::fs::write(
        root.join("tests/Mockery.crucible.md"),
        r#"# Mockery

```php
interface Gateway
{
    public function charge(int $amount): bool;
}

it('uses shouldReceive', function (): void {
    $mock = Mockery::mock(Gateway::class);
    $mock->shouldReceive('charge')->once()->with(50)->andReturn(true);
    expect($mock->charge(50))->toBeTrue();
});

it('fails an unmet mockery expectation', function (): void {
    $mock = Mockery::mock(Gateway::class);
    $mock->shouldReceive('charge')->once()->andReturn(true);
    expect(1)->toBe(1);
});
```
"#,
    )
    .unwrap();
    let output = output(
        "mockery-runner",
        &root,
        &["mockery"],
        &[],
        "tests/Mockery.crucible.md",
    );
    let outcomes = finished(&frames(&output), "tests/Mockery.crucible.md", "outcome")
        .into_iter()
        .map(|(id, outcome)| (id.to_owned(), outcome.to_owned()))
        .collect::<BTreeMap<_, _>>();
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(
        outcomes.get("it uses shouldReceive").map(String::as_str),
        Some("pass")
    );
    assert_eq!(
        outcomes
            .get("it fails an unmet mockery expectation")
            .map(String::as_str),
        Some("fail")
    );
}

#[test]
fn property_tests_and_the_expanded_arch_rules_work() {
    let root = scratch("property-arch");
    std::fs::create_dir_all(root.join("tests")).unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("src/FinalThing.php"),
        "<?php\ndeclare(strict_types=1);\nnamespace App;\nfinal class FinalThing {}\n",
    )
    .unwrap();
    std::fs::write(
        root.join("tests/Prop.crucible.md"),
        r#"# Property and arch

```php
property('adds positive numbers', Gen::int(1, 5), Gen::int(1, 5), function (int $a, int $b): void {
    expect($a + $b)->toBeGreaterThan(1);
});

arch('the source is final and strict')->expect('App')->toBeFinal()->toUseStrictTypes();

arch('the source has the class suffix')->expect('App')->toHaveSuffix('Thing');
```
"#,
    )
    .unwrap();
    let output = output(
        "property-arch-runner",
        &root,
        &[],
        &["src"],
        "tests/Prop.crucible.md",
    );
    let outcomes = finished(&frames(&output), "tests/Prop.crucible.md", "outcome")
        .into_iter()
        .map(|(id, outcome)| (id.to_owned(), outcome.to_owned()))
        .collect::<BTreeMap<_, _>>();
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(
        outcomes.get("adds positive numbers").map(String::as_str),
        Some("pass"),
        "out: {}\nerr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        outcomes
            .get("the source is final and strict")
            .map(String::as_str),
        Some("pass")
    );
    assert_eq!(
        outcomes
            .get("the source has the class suffix")
            .map(String::as_str),
        Some("pass")
    );
}

#[test]
fn a_filter_runs_the_tests_whose_id_holds_the_text_in_any_case() {
    let frames = filtered("filter-text", "ASKS each", RUNNER);
    assert_eq!(
        table(&[("it asks each item", "pass")]),
        finished(&frames, RUNNER, "outcome")
    );
    // Every other test and row of the file.
    assert_eq!(57, left_out(&frames));
}

#[test]
fn a_filter_that_parses_as_a_pattern_is_one() {
    let frames = filtered(
        "filter-pattern",
        "/reads (named rows|a list)#(one|0)$/",
        RUNNER,
    );
    assert_eq!(
        table(&[
            ("it reads named rows#one", "pass"),
            ("it reads a list#0", "pass")
        ]),
        finished(&frames, RUNNER, "outcome")
    );
}

#[test]
fn a_star_stands_for_any_run_of_characters_and_the_rest_is_text() {
    let frames = filtered("filter-star", "it fails a shape*(it|missing)", RUNNER);
    assert_eq!(table(&[]), finished(&frames, RUNNER, "outcome"));
    let frames = filtered("filter-star-hit", "fails a shape*names", RUNNER);
    assert_eq!(
        table(&[("it fails a shape missing a key it names", "fail")]),
        finished(&frames, RUNNER, "outcome")
    );
}

#[test]
fn a_test_whose_dependency_the_filter_left_out_is_skipped_and_says_so() {
    let frames = filtered("filter-depends", "reads both steps", RUNNER);
    assert_eq!(
        table(&[("it reads both steps", "skip")]),
        finished(&frames, RUNNER, "outcome")
    );
    let messages = finished(&frames, RUNNER, "message");
    assert!(
        messages["it reads both steps"].ends_with("which the filter left out"),
        "{}",
        messages["it reads both steps"]
    );
}

fn frames(output: &Output) -> Vec<Frame> {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| {
            Frame::parse(line).unwrap_or_else(|e| {
                panic!("{e}\nstderr: {}", String::from_utf8_lossy(&output.stderr))
            })
        })
        .collect()
}

/// The frames the runner wrote for a fixture file, the fixture's `src`
/// declared as its source, and its exit code.
fn run(test: &str, declared: &[&str], file: &str) -> (Vec<Frame>, i32) {
    let output = output(test, &fixture(), declared, &["src"], file);
    (frames(&output), output.status.code().unwrap())
}

/// Each finished test's id after `file::`, with `field` of its finish.
fn finished(frames: &[Frame], file: &str, field: &str) -> BTreeMap<String, String> {
    frames
        .iter()
        .filter(|frame| frame.event == "test:finish")
        .map(|frame| {
            let id = frame.payload["id"].as_str().unwrap();
            let id = id.strip_prefix(&format!("{file}::")).unwrap().to_owned();
            let value = frame
                .payload
                .get(field)
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_owned();
            (id, value)
        })
        .collect()
}

/// Each test named holds the message given, the first that does not named.
fn messages_hold(messages: &BTreeMap<String, String>, expected: &[(&str, &str)]) {
    for (test, message) in expected {
        assert_eq!(
            Some(*message),
            messages.get(*test).map(String::as_str),
            "the message of {test}"
        );
    }
}

fn table(rows: &[(&str, &str)]) -> BTreeMap<String, String> {
    rows.iter()
        .map(|(id, value)| ((*id).to_owned(), (*value).to_owned()))
        .collect()
}

#[test]
fn each_test_ends_as_its_kind_says() {
    let (frames, code) = run("kinds", &[], RUNNER);
    assert_eq!(0, code);

    let expected = table(&[
        ("it passes", "pass"),
        ("it fails", "fail"),
        ("it errors", "error"),
        ("it asserts nothing", "risky"),
        ("it is skipped", "skip"),
        ("it is skipped by a condition", "skip"),
        ("it skips itself", "skip"),
        ("it throws as declared", "pass"),
        ("it fails when nothing is thrown", "fail"),
        ("names itself without it", "pass"),
        ("it reads named rows#one", "pass"),
        ("it reads named rows#two", "pass"),
        ("it reads a list#0", "pass"),
        ("it reads a list#1", "pass"),
        ("it calls a dataset closure#made", "pass"),
        ("outer > it sees both hooks", "pass"),
        ("it sees the file hook alone", "pass"),
        ("it knows its own folder", "pass"),
        ("it takes the trait its scope names", "pass"),
        ("it prints", "pass"),
        ("it throws through a matcher", "pass"),
        (
            "it is the running test to test() with no description",
            "pass",
        ),
        ("it asks each item", "pass"),
        ("it fails the first item that does not hold", "fail"),
        ("it matches a shape", "pass"),
        (
            "it fails a shape at the first place it stops fitting",
            "fail",
        ),
        ("it fails a shape missing a key it names", "fail"),
        (
            "asserted after > it is not risky when its teardown asserts",
            "pass",
        ),
        ("it takes a matcher a file adds", "pass"),
        ("it fails as the added matcher fails", "fail"),
        ("it turns an added matcher around", "pass"),
        (
            "it reaches a method the value answers through __call",
            "pass",
        ),
        ("it decodes JSON and expects what it holds", "pass"),
        (
            "it reads json() as the matcher, never as the value's own method",
            "fail",
        ),
        ("it opens a note", "pass"),
        ("it tags the note", "pass"),
        ("it reads both steps", "pass"),
        ("it takes its row before the step#0", "pass"),
        ("a block > it starts", "pass"),
        ("a block > it goes on from its own block", "pass"),
        ("it waits on a step that failed", "skip"),
        ("it names a step that is not above it", "error"),
        ("it names a step with rows", "error"),
        ("it waits until it holds", "pass"),
        (
            "it fails with the last answer when the time runs out",
            "fail",
        ),
        ("it waits on a closure alone", "error"),
        ("it waits on a path with no one to watch it", "pass"),
        ("only the Wiki module uses the Wiki module", "fail"),
        ("the Wiki module is used inside the modules", "pass"),
        ("a name spelled like a class is no use of it", "pass"),
        ("a grouped import is a use", "fail"),
        ("the Wiki module declares strict types", "pass"),
        ("every module declares strict types", "fail"),
        ("the Wiki handlers are final", "pass"),
        ("every handler is final", "fail"),
        ("a rule about no class", "fail"),
        ("a rule with no expectation", "fail"),
        ("a rule crucible does not judge", "error"),
    ]);
    assert_eq!(expected, finished(&frames, RUNNER, "outcome"));
}

#[test]
fn the_stream_is_one_suite_numbered_without_a_gap() {
    let (frames, _) = run("stream", &[], RUNNER);
    assert_eq!("suite:start", frames.first().unwrap().event);
    assert_eq!("suite:finish", frames.last().unwrap().event);
    for (at, frame) in frames.iter().enumerate() {
        assert_eq!(at as u64 + 1, frame.seq);
    }
}

#[test]
fn what_a_test_prints_comes_as_its_output() {
    let (frames, _) = run("output", &[], RUNNER);
    let output = frames
        .iter()
        .find(|frame| frame.event == "test:output")
        .expect("the printing test's output");
    assert_eq!(format!("{RUNNER}::it prints"), output.payload["id"]);
    assert_eq!("said", output.payload["output"]);
}

#[test]
fn a_failure_says_what_was_expected() {
    let (frames, _) = run("failure", &[], RUNNER);
    let messages = finished(&frames, RUNNER, "message");
    messages_hold(
        &messages,
        &[
            ("it fails", "Expected 1 to be identical to 2."),
            (
                "it fails the first item that does not hold",
                "Expected \"two\" to be an int.",
            ),
            (
                "it fails a shape at the first place it stops fitting",
                "Expected the value to match array{id: int, tags: list<string>}.\n$.tags[1]: expected string, got 2",
            ),
            (
                "it fails a shape missing a key it names",
                "Expected the value to match array{id: int, email: non-empty-string}.\n$.email: missing, expected non-empty-string",
            ),
            (
                "it fails as the added matcher fails",
                "3 is odd\nExpected 1 to be identical to 0.",
            ),
        ],
    );
}

#[test]
fn a_step_runs_once_the_step_above_it_passed() {
    let (frames, code) = run("headings", &[], STEPS);
    assert_eq!(0, code);
    assert_eq!(
        table(&[
            ("it runs before any step", "pass"),
            ("it opens the note", "pass"),
            ("it tags the note", "pass"),
            ("it checks the tag twice", "pass"),
            ("it reads the tagged note", "pass"),
            ("it fails while reading", "fail"),
            ("it shares the note", "skip"),
            ("it archives the note", "skip"),
            ("it runs under a plain heading", "pass"),
        ]),
        finished(&frames, STEPS, "outcome")
    );
    let messages = finished(&frames, STEPS, "message");
    assert_eq!(
        "the step above, `Step 3: read it back`, did not pass",
        messages["it shares the note"]
    );
    assert_eq!(
        "the step above, `Step 4: share it`, did not pass",
        messages["it archives the note"]
    );
}

#[test]
fn a_pest_dependency_says_why_it_did_not_run() {
    let (frames, _) = run("depends", &[], RUNNER);
    let messages = finished(&frames, RUNNER, "message");
    assert_eq!(
        "it depends on `it fails`, which did not pass",
        messages["it waits on a step that failed"]
    );
    let missing = &messages["it names a step that is not above it"];
    assert!(missing.contains("it names a step that is not above it depends on `it comes later`, and no test above it has that name"), "{missing}");
    let rows = &messages["it names a step with rows"];
    assert!(rows.contains("it names a step with rows depends on `it reads a list`, which runs once per dataset row: a step waits on one value"), "{rows}");
}

#[test]
fn a_wait_fails_with_its_last_answer() {
    let (frames, _) = run("eventually", &[], RUNNER);
    let messages = finished(&frames, RUNNER, "message");
    assert_eq!(
        "After 0.05 s of asking: Expected 1 to be identical to 2.",
        messages["it fails with the last answer when the time runs out"]
    );
    let alone = &messages["it waits on a closure alone"];
    assert!(
        alone.contains("eventually asks a closure anew on each try, and this is int"),
        "{alone}"
    );
}

#[test]
fn a_file_that_runs_alone_says_so_before_its_tests() {
    let output = case(
        "alone",
        "alone();\nit('runs', function (): void { expect(true)->toBeTrue(); });",
        &[],
        &[],
    );

    let frames = frames(&output);
    let events: Vec<&str> = frames.iter().map(|frame| frame.event.as_str()).collect();
    assert_eq!(
        vec![
            "suite:alone",
            "suite:start",
            "test:start",
            "test:finish",
            "suite:finish"
        ],
        events
    );
    assert_eq!("tests/Case.crucible.md", frames[0].payload["file"]);
}

#[test]
fn an_arch_rule_names_each_class_that_breaks_it() {
    let (frames, _) = run("arch", &[], RUNNER);
    let messages = finished(&frames, RUNNER, "message");
    assert_eq!(
        "Expected Fixture\\Modules\\Wiki to be used only in Fixture\\Modules\\Wiki.\n\
         Fixture\\Modules\\Chat\\Handlers\\Send uses Fixture\\Modules\\Wiki\\Page",
        messages["only the Wiki module uses the Wiki module"]
    );
    assert_eq!(
        "Expected Fixture\\Modules\\Chat\\Topic to be used only in Fixture\\Modules\\Wiki.\n\
         Fixture\\Modules\\Chat\\Handlers\\Ping uses Fixture\\Modules\\Chat\\Topic",
        messages["a grouped import is a use"]
    );
    assert_eq!(
        "Expected Fixture\\Modules to use strict types.\n\
         Fixture\\Modules\\Chat\\Handlers\\Send does not declare strict types",
        messages["every module declares strict types"]
    );
    messages_hold(
        &messages,
        &[
            (
                "every handler is final",
                "Expected Fixture\\Modules\\*\\Handlers\\* to be final.\nFixture\\Modules\\Chat\\Handlers\\Send is not final",
            ),
            (
                "a rule about no class",
                "Nothing in the source matches Fixture\\Nowhere: a rule about no class enforces nothing.",
            ),
            (
                "a rule with no expectation",
                "An arch rule states what holds after ->expect(): this one states nothing.",
            ),
        ],
    );
    let unjudged = &messages["a rule crucible does not judge"];
    assert!(
        unjudged.contains("crucible does not judge toHaveMagic yet."),
        "{unjudged}"
    );
}

#[test]
fn an_arch_rule_needs_the_source_declared() {
    let output = case(
        "no-source",
        "arch('stays apart')->expect('App')->toBeFinal();",
        &[],
        &[],
    );

    let frames = frames(&output);
    assert_eq!(
        table(&[("stays apart", "error")]),
        finished(&frames, "tests/Case.crucible.md", "outcome")
    );
    let message = &finished(&frames, "tests/Case.crucible.md", "message")["stays apart"];
    assert!(
        message.contains("An arch rule reads the source the run declares, the code the project owns, and this run declares none."),
        "{message}"
    );
}

#[test]
fn a_source_that_is_no_folder_refuses_the_run() {
    let output = case("bad-source", PLAIN, &[], &["lib"]);

    assert_eq!(Some(crucible_php::NOT_LOADED), output.status.code());
    assert!(output.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("the source names lib, which is no folder under the root")
    );
}

#[test]
fn the_declared_phpunit_names_hold() {
    let (frames, code) = run("phpunit", &["phpunit"], PHPUNIT);
    assert_eq!(0, code);

    let expected = table(&[
        (
            "it runs the class hook, then setUp, before the first test",
            "pass",
        ),
        ("it tears down after each test", "pass"),
        ("it counts what was asserted another way", "pass"),
        ("it skips by the PHPUnit name", "skip"),
        ("it passes each assertion", "pass"),
        ("it fails an assertion with its message first", "fail"),
        ("it fails by fail", "fail"),
        ("it throws its failures as the PHPUnit names", "pass"),
        ("it says an expectation's message first", "fail"),
        ("it judges a constraint by its public matches", "pass"),
        ("it turns a constraint around", "pass"),
        (
            "it fails a constraint with its description and what it adds",
            "fail",
        ),
        (
            "it fails a turned constraint with the one it turned",
            "fail",
        ),
        (
            "it keeps the comparison a replaced evaluate hands to fail",
            "pass",
        ),
        ("it holds a replaced evaluate", "pass"),
        ("it fails with what the exporter shows", "fail"),
        ("it ends a description's own sentence once", "fail"),
    ]);
    assert_eq!(expected, finished(&frames, PHPUNIT, "outcome"));
}

#[test]
fn a_phpunit_failure_says_its_message_then_what_did_not_hold() {
    let (frames, _) = run("phpunit-messages", &["phpunit"], PHPUNIT);
    let messages = finished(&frames, PHPUNIT, "message");
    messages_hold(
        &messages,
        &[
            (
                "it fails an assertion with its message first",
                "the counts\nExpected that 2 is identical to 1.",
            ),
            ("it fails by fail", "stop"),
            (
                "it says an expectation's message first",
                "the one\nExpected 1 to be identical to 2.",
            ),
            (
                "it fails a constraint with its description and what it adds",
                "odd\nThis does not hold: 3 is even.\n3 leaves 1",
            ),
            (
                "it fails a turned constraint with the one it turned",
                "This does not hold: it is not so that a row 1 is in the table.",
            ),
            (
                "it fails with what the exporter shows",
                "This does not hold: an array has the subset [\"a\" => 2].",
            ),
            (
                "it ends a description's own sentence once",
                "This does not hold: it was said.",
            ),
        ],
    );
}

/// A project of one test file extending `PHPUnit\Framework\TestCase`.
fn phpunit_project(test: &str, body: &str) -> PathBuf {
    let root = scratch(test);
    std::fs::create_dir_all(root.join("tests")).unwrap();
    std::fs::write(
        root.join("tests/Case.crucible.md"),
        format!("# Case\n\n```php\n{body}\n```\n"),
    )
    .unwrap();
    root
}

/// A project of one test document, `tests/Case.crucible.md` holding `body`, run with
/// `declared` and `source`, then removed: what the runner wrote.
fn case(test: &str, body: &str, declared: &[&str], source: &[&str]) -> Output {
    let root = phpunit_project(test, body);
    let output = output(
        &format!("{test}-runner"),
        &root,
        declared,
        source,
        "tests/Case.crucible.md",
    );
    std::fs::remove_dir_all(&root).unwrap();
    output
}

/// A project of one file, `file` holding `content`, run with `source`, then removed.
fn one_file(test: &str, file: &str, content: &str, source: &[&str]) -> Output {
    let base = scratch(test);
    let path = base.join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, content).unwrap();
    let output = output(&format!("{test}-runner"), &base, &[], source, file);
    std::fs::remove_dir_all(&base).unwrap();
    output
}

const PLAIN: &str = "abstract class Plain extends PHPUnit\\Framework\\TestCase {}\nuses(Plain::class);\nit('runs', function (): void { expect(true)->toBeTrue(); });";

#[test]
fn an_undeclared_name_is_never_aliased_and_its_miss_says_so() {
    let output = case("undeclared", PLAIN, &[], &[]);

    assert_eq!(Some(crucible_php::NOT_LOADED), output.status.code());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("Class \"PHPUnit\\Framework\\TestCase\" not found; crucible answers it when the run declares the phpunit names"),
        "{stderr}"
    );
}

#[test]
fn an_unknown_declaration_refuses_the_run() {
    let output = case("unknown", PLAIN, &["phpunit", "pest"], &[]);

    assert_eq!(Some(crucible_php::NOT_LOADED), output.status.code());
    assert!(output.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("no foreign names are declared as pest; crucible knows phpunit, mockery")
    );
}

#[test]
fn a_name_declared_before_the_bootstrap_refuses_the_run() {
    let root = phpunit_project("declared", PLAIN);
    std::fs::write(
        root.join("prepend.php"),
        "<?php namespace PHPUnit\\Framework; class Assert {}",
    )
    .unwrap();
    let base = scratch("declared-runner");
    let runner = Runner::install(&base).unwrap();
    let output = std::process::Command::new("php")
        .arg("-d")
        // Quoted: Windows' short temp path, RUNNER~1, is not a bare ini value.
        .arg(format!(
            "auto_prepend_file=\"{}\"",
            root.join("prepend.php").display()
        ))
        .arg(runner.dir().join("runner.php"))
        .arg(runner.dir().join("rules.json"))
        .arg("")
        .arg(&root)
        .arg("tests/Case.crucible.md")
        .arg("phpunit")
        .arg("")
        .arg("")
        .arg("")
        .arg("")
        .arg("")
        .output()
        .unwrap();
    std::fs::remove_dir_all(&base).unwrap();
    std::fs::remove_dir_all(&root).unwrap();

    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        Some(crucible_php::NOT_LOADED),
        output.status.code(),
        "{said}"
    );
    assert!(output.stdout.is_empty(), "{said}");
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("PHPUnit\\Framework\\Assert already declared before the bootstrap")
    );
}

#[test]
fn a_class_teardown_that_throws_breaks_the_file_after_its_tests() {
    let output = case(
        "teardown",
        "abstract class Leaky extends PHPUnit\\Framework\\TestCase { public static function tearDownAfterClass(): void { throw new RuntimeException('left open'); } }\nuses(Leaky::class);\nit('runs', function (): void { expect(true)->toBeTrue(); });",
        &["phpunit"],
        &[],
    );

    assert_eq!(Some(crucible_php::NOT_LOADED), output.status.code());
    assert_eq!(
        table(&[("it runs", "pass")]),
        finished(&frames(&output), "tests/Case.crucible.md", "outcome")
    );
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("tearDownAfterClass: RuntimeException: left open")
    );
}

#[test]
fn the_file_hooks_run_once_after_the_class_hook_and_around_every_test() {
    let output = case(
        "file-hooks",
        "abstract class Opened extends PHPUnit\\Framework\\TestCase { public static function setUpBeforeClass(): void { $GLOBALS['order'][] = 'class'; } }\n\
         uses(Opened::class);\n\
         beforeAll(static function (): void { $GLOBALS['order'][] = 'file'; });\n\
         afterAll(static function (): void { throw new RuntimeException('closed after ' . count($GLOBALS['order'])); });\n\
         it('sees the hooks', function (): void { $GLOBALS['order'][] = 'test'; expect($GLOBALS['order'])->toBe(['class', 'file', 'test']); });\n\
         it('sees them once', function (): void { $GLOBALS['order'][] = 'test'; expect($GLOBALS['order'])->toBe(['class', 'file', 'test', 'test']); });",
        &["phpunit"],
        &[],
    );

    assert_eq!(Some(crucible_php::NOT_LOADED), output.status.code());
    assert_eq!(
        table(&[("it sees the hooks", "pass"), ("it sees them once", "pass")]),
        finished(&frames(&output), "tests/Case.crucible.md", "outcome")
    );
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("afterAll: RuntimeException: closed after 4")
    );
}

#[test]
fn a_file_hook_inside_describe_is_refused() {
    let output = case(
        "file-hook-describe",
        "describe('block', function (): void { beforeAll(static function (): void {}); });",
        &[],
        &[],
    );

    assert_eq!(Some(crucible_php::NOT_LOADED), output.status.code());
    assert!(String::from_utf8_lossy(&output.stderr).contains(
        "a file hook runs once for the whole file, so it is declared outside describe()"
    ));
}

#[test]
fn a_file_that_does_not_load_exits_two_with_no_events() {
    let output = one_file(
        "broken",
        "tests/Broken.crucible.md",
        "# Broken\n\n```php\nthis is not php;\n```\n",
        &[],
    );

    assert_eq!(Some(crucible_php::NOT_LOADED), output.status.code());
    assert!(output.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("tests/Broken.crucible.md did not load")
    );
}

#[test]
fn discovery_sees_the_fixture() {
    assert_eq!(
        vec![PHPUNIT, RUNNER, STEPS],
        discover(&fixture(), &[PathBuf::from("tests")], &[]).unwrap()
    );
}

const INLINE: &str = "inline/Temperature.php";

#[test]
fn the_tests_inside_a_source_file_run_as_crucible_names_them() {
    let (frames, code) = run("inline", &[], INLINE);
    assert_eq!(0, code, "{frames:?}");
    assert_eq!(
        table(&[
            ("Temperature#crucible 1", "pass"),
            ("Temperature::fahrenheit#freezing", "pass"),
            ("Temperature::fahrenheit#check 2", "pass"),
            ("Temperature::fahrenheit#a wrong claim", "fail"),
            ("Temperature::fahrenheit#crucible 1", "pass"),
            ("Temperature::fahrenheit#crucible 2", "fail"),
            ("Temperature::kelvin#below absolute zero", "pass"),
            ("Temperature::kelvin#the wrong exception", "fail"),
            ("Temperature::kelvin#nothing thrown", "fail"),
            ("Temperature::kelvin#it runs", "pass"),
            ("Temperature::round#a private helper", "pass"),
            ("Temperature::scale#an instance each", "pass"),
            ("Temperature::scale#by name", "pass"),
            ("Temperature::broken#check 1", "error"),
            ("celsius#check 1", "pass"),
            ("celsius#crucible 1", "pass"),
        ]),
        finished(&frames, INLINE, "outcome")
    );
    let messages = finished(&frames, INLINE, "message");
    assert!(
        messages["Temperature::fahrenheit#a wrong claim"].contains("to equal 33"),
        "{messages:?}"
    );
    assert!(
        messages["Temperature::kelvin#the wrong exception"]
            .contains("to throw RangeException, it threw InvalidArgumentException"),
        "{messages:?}"
    );
    assert!(
        messages["Temperature::kelvin#nothing thrown"].contains("and it returned 273.15"),
        "{messages:?}"
    );
}

#[test]
fn a_doctest_that_does_not_parse_stops_the_file_and_names_it() {
    let output = one_file(
        "inline-broken-root",
        "app/Broken.php",
        "<?php\n\nfinal class Broken\n{\n    /**\n     * @crucible expect(1)->toBe(\n     */\n    public static function one(): int { return 1; }\n}\n",
        &["app"],
    );

    assert_eq!(Some(crucible_php::NOT_LOADED), output.status.code());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("the @crucible doctest on Broken::one does not parse"),
        "{stderr}"
    );
    assert!(stderr.contains("in `expect(1)->toBe(`"), "{stderr}");
}

/// Writes `markdown` to `file` under a fresh root and returns that root.
fn write_case(test: &str, file: &str, markdown: &str) -> PathBuf {
    let root = scratch(test);
    let path = root.join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, markdown).unwrap();
    root
}

/// Outcome and message of every test: finish, keyed by the full test id.
fn by_id(frames: &[Frame]) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    let mut outcomes = BTreeMap::new();
    let mut messages = BTreeMap::new();
    for frame in frames.iter().filter(|frame| frame.event == "test:finish") {
        let id = frame.payload["id"].as_str().unwrap().to_owned();
        outcomes.insert(
            id.clone(),
            frame.payload["outcome"].as_str().unwrap().to_owned(),
        );
        messages.insert(
            id,
            frame
                .payload
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_owned(),
        );
    }
    (outcomes, messages)
}

/// Writes and runs one Markdown document, returning its output and per-test maps.
fn run_markdown(
    test: &str,
    file: &str,
    markdown: &str,
) -> (Output, BTreeMap<String, String>, BTreeMap<String, String>) {
    let root = write_case(&format!("{test}-root"), file, markdown);
    let output = output(test, &root, &[], &[], file);
    let (outcomes, messages) = by_id(&frames(&output));
    let _ = std::fs::remove_dir_all(&root);
    (output, outcomes, messages)
}

#[test]
fn markdown_workbooks_split_cells_share_definitions_and_carry_anchors() {
    let root = write_case(
        "workbook",
        "tests/Workbook.crucible.md",
        r#"# Cart

Documentation only.

## Totals

```php
trait WorkbookTrait
{
    public function helper(): string
    {
        return 'cell';
    }
}

function workbook_double(int $n): int
{
    return $n * 2;
}

it('adds the lines', function (): void {
    expect(workbook_double(2))->toBe(4);
});
```

## Discounts

```php
uses(WorkbookTrait::class);

it('applies the code', function (): void {
    expect(workbook_double(3))->toBe(6);
    expect($this->helper())->toBe('cell');
});
```

## Snapshots

```php
it('snapshots the same name', function (): void {
    expect('value')->toMatchSnapshot();
});
```

## Broken

```php
function broken( {
```

## After

```php
it('runs after a broken cell', function (): void {
    expect(workbook_double(4))->toBe(8);
});
```
"#,
    );
    let output = output(
        "workbook-runner",
        &root,
        &[],
        &[],
        "tests/Workbook.crucible.md",
    );
    let (outcomes, _) = by_id(&frames(&output));
    let snap = std::fs::read_to_string(root.join("tests/__snapshots__/Workbook.crucible.md.snap"))
        .unwrap_or_default();
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(
        outcomes,
        table(&[
            (
                "tests/Workbook.crucible.md#totals::it adds the lines",
                "pass"
            ),
            (
                "tests/Workbook.crucible.md#discounts::it applies the code",
                "pass"
            ),
            (
                "tests/Workbook.crucible.md#snapshots::it snapshots the same name",
                "pass"
            ),
            ("tests/Workbook.crucible.md#broken::compile error", "error"),
            (
                "tests/Workbook.crucible.md#after::it runs after a broken cell",
                "pass"
            ),
        ]),
        "outcomes: {outcomes:?}\nstderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        snap.contains("snapshots::it snapshots the same name 1"),
        "snapshot: {snap}"
    );
    assert_eq!(Some(0), output.status.code());
}

#[test]
fn markdown_workbook_at_file_marker_splits_a_heading() {
    let (output, outcomes, _) = run_markdown(
        "at-file",
        "tests/Split.crucible.md",
        r#"# Split

## Extra

```php
it('one', function (): void { expect(1)->toBe(1); });
```

```php
/** @file Second */
it('two', function (): void { expect(2)->toBe(2); });
```
"#,
    );
    assert_eq!(
        outcomes.keys().cloned().collect::<Vec<_>>(),
        vec![
            "tests/Split.crucible.md#extra::it one".to_owned(),
            "tests/Split.crucible.md#second::it two".to_owned(),
        ],
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn markdown_workbook_refuses_a_dependency_across_cells() {
    let (_, outcomes, messages) = run_markdown(
        "workbook-depends",
        "tests/Depends.crucible.md",
        r#"# Depends

## One

```php
it('a', function (): void { expect(1)->toBe(1); })->depends('it b');
```

## Two

```php
it('b', function (): void { expect(2)->toBe(2); });
```
"#,
    );
    assert_eq!(
        outcomes,
        table(&[
            ("tests/Depends.crucible.md#one::it a", "error"),
            ("tests/Depends.crucible.md#two::it b", "pass"),
        ]),
        "{outcomes:?}"
    );
    assert!(
        messages["tests/Depends.crucible.md#one::it a"].contains("declared in another test file"),
        "{}",
        messages["tests/Depends.crucible.md#one::it a"]
    );
}

#[test]
fn markdown_commonmark_fences_and_block_open_tags_compile() {
    let (output, outcomes, _) = run_markdown(
        "commonmark",
        "tests/Common.crucible.md",
        r#"# CommonMark

~~~php title="one"
<?php
it('runs a tilde fence', function (): void {
    expect(true)->toBeTrue();
});
~~~

   ```php extra
it('runs an indented fence', function (): void {
    expect(2)->toBe(2);
});
   ```

```text
it('is not code', function (): void { expect(false)->toBeTrue(); });
```
"#,
    );
    assert_eq!(
        outcomes,
        table(&[
            ("tests/Common.crucible.md::it runs a tilde fence", "pass"),
            (
                "tests/Common.crucible.md::it runs an indented fence",
                "pass"
            ),
        ]),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn double_engine_harvests_matchers_specificity_returns_defaults_and_assertion_counts() {
    let root = write_case(
        "double-harvest",
        "tests/Harvest.crucible.md",
        r#"# Harvest

```php
use Crucible2\Runner\Double\Argument;

interface Ledger
{
    public function add(string $key, int $amount = 0): bool;
    public function name(): string;
    public function total(): int;
    public function status(): Status;
    public function itself(): self;
}

enum Status: string
{
    case Open = 'open';
    case Closed = 'closed';
}

it('matches arguments with matcher objects', function (): void {
    $mock = $this->createMock(Ledger::class);
    $mock->method('add')->with(Argument::type('string'), Argument::any())->willReturn(true);
    expect($mock->add('a', 1))->toBeTrue();
    expect($mock->add('b', 0))->toBeTrue();
});

it('captures and accepts remaining arguments', function (): void {
    $mock = $this->createMock(Ledger::class);
    $captured = null;
    $mock->method('add')->with(Argument::capture($captured), Argument::remaining())->willReturn(true);
    expect($mock->add('key', 7))->toBeTrue();
    expect($captured)->toBe('key');
});

it('prefers specific expectations and returns sequentially', function (): void {
    $mock = $this->createMock(Ledger::class);
    $mock->method('add')->with(Argument::any(), Argument::any())->willReturn(false);
    $mock->method('add')->with('x', 1)->willReturn(true);
    $mock->method('total')->willReturn(1, 2);
    expect($mock->add('x', 1))->toBeTrue();
    expect($mock->add('y', 2))->toBeFalse();
    expect($mock->total())->toBe(1);
    expect($mock->total())->toBe(2);
    expect($mock->total())->toBe(2);
});

it('returns safe defaults by type', function (): void {
    $mock = $this->createMock(Ledger::class);
    expect($mock->name())->toBe('');
    expect($mock->total())->toBe(0);
    expect($mock->status())->toBe(Status::Open);
    expect($mock->itself())->toBe($mock);
});

it('counts verified expectations as assertions', function (): void {
    $mock = $this->createMock(Ledger::class);
    $mock->expects($this->once())->method('add')->with('x')->willReturn(true);
    $mock->add('x');
});

expect()->extend('toBeSeven', function (): void {
    expect($this->value)->toBe(7);
});

it('negates an added matcher when its positive form fails', function (): void {
    expect(8)->not->toBeSeven();
});

it('fails a negated added matcher when its positive form holds', function (): void {
    expect(7)->not->toBeSeven();
});

it('shows a toThrow failure message', function (): void {
    expect(function (): void {
        throw new RuntimeException('nope');
    })->toThrow(RuntimeException::class, 'boom', 'the top message');
});
```
"#,
    );
    let output = output(
        "double-harvest-runner",
        &root,
        &[],
        &[],
        "tests/Harvest.crucible.md",
    );
    let (outcomes, messages) = by_id(&frames(&output));
    let _ = std::fs::remove_dir_all(&root);
    let base = "tests/Harvest.crucible.md::";
    let renamed = |rows: &[(&str, &str)]| -> BTreeMap<String, String> {
        rows.iter()
            .map(|(id, value)| ((*id).to_owned(), (*value).to_owned()))
            .collect()
    };
    assert_eq!(
        outcomes
            .iter()
            .map(|(id, value)| (id.strip_prefix(base).unwrap().to_owned(), value.clone()))
            .collect::<BTreeMap<_, _>>(),
        renamed(&[
            ("it matches arguments with matcher objects", "pass"),
            ("it captures and accepts remaining arguments", "pass"),
            (
                "it prefers specific expectations and returns sequentially",
                "pass"
            ),
            ("it returns safe defaults by type", "pass"),
            ("it counts verified expectations as assertions", "pass"),
            (
                "it negates an added matcher when its positive form fails",
                "pass"
            ),
            (
                "it fails a negated added matcher when its positive form holds",
                "fail"
            ),
            ("it shows a toThrow failure message", "fail"),
        ]),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let message = &messages["tests/Harvest.crucible.md::it shows a toThrow failure message"];
    assert!(
        message.starts_with("the top message\nExpected"),
        "{message}"
    );
}

#[test]
fn frontmatter_declares_uses_datasets_context_and_cell_overrides() {
    let root = scratch("frontmatter");
    std::fs::create_dir_all(root.join("tests")).unwrap();
    std::fs::write(
        root.join("tests/crucible.md"),
        r#"---
crucible:
  vars:
    scope_var: from-scope
  refs:
    ticket: PROJ-9
---

# Scope
"#,
    )
    .unwrap();
    std::fs::write(
        root.join("tests/Front.crucible.md"),
        r#"---
crucible:
  uses: [FrontTrait]
  vars:
    source: src
    threshold: 3
  refs:
    ticket: PROJ-1
  tags: [auth, "ticket:PROJ-1"]
  group: [fast]
  datasets:
    rows:
      - { n: 2 }
      - { n: 3 }
  cells:
    second:
      skip: "cell skipped"
    third:
      vars:
        source: third-src
---
# Front

```php
trait FrontTrait
{
    public function traitName(): string
    {
        return 'trait';
    }
}

it('reads frontmatter through meta and parameters', function (string $source, int $threshold): void {
    expect($source)->toBe('src');
    expect($threshold)->toBe(3);
    expect(meta('refs.ticket'))->toBe('PROJ-1');
    expect(meta('scope_var'))->toBe('from-scope');
    expect(meta('tags'))->toBe(['auth', 'ticket:PROJ-1']);
    expect($this->meta('source'))->toBe('src');
    expect($this->traitName())->toBe('trait');
});

it('reads frontmatter datasets', function (int $n): void {
    expect($n)->toBeGreaterThan(0);
})->with('rows');
```

## Second

```php
it('is skipped by the cell frontmatter', function (): void {
    expect(false)->toBeTrue();
});
```

## Third

```php
it('reads the cell vars', function (): void {
    expect(meta('source'))->toBe('third-src');
    expect(meta('refs.ticket'))->toBe('PROJ-1');
});
```
"#,
    )
    .unwrap();
    let output = output(
        "frontmatter-runner",
        &root,
        &[],
        &[],
        "tests/Front.crucible.md",
    );
    let (outcomes, messages) = by_id(&frames(&output));
    let _ = std::fs::remove_dir_all(&root);
    let base = "tests/Front.crucible.md";
    assert_eq!(
        outcomes,
        table(&[
            (
                "tests/Front.crucible.md#front::it reads frontmatter through meta and parameters",
                "pass"
            ),
            (
                "tests/Front.crucible.md#front::it reads frontmatter datasets#0",
                "pass"
            ),
            (
                "tests/Front.crucible.md#front::it reads frontmatter datasets#1",
                "pass"
            ),
            (
                "tests/Front.crucible.md#second::it is skipped by the cell frontmatter",
                "skip"
            ),
            (
                "tests/Front.crucible.md#third::it reads the cell vars",
                "pass"
            ),
        ]),
        "stderr: {}\noutcomes: {outcomes:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        "cell skipped",
        messages[&format!("{base}#second::it is skipped by the cell frontmatter")]
    );
}

#[test]
fn selection_criteria_match_tags_refs_and_groups() {
    let root = write_case(
        "selection-criteria",
        "tests/Criteria.crucible.md",
        r#"---
crucible:
  tags: [auth, slow]
  refs:
    ticket: PROJ-1
  group: [fast]
  cells:
    billing:
      tags: [billing]
      refs:
        ticket: PROJ-2
      group: [slow]
    excluded:
      tags: [legacy]
      refs:
        owner: old
---
# Auth

```php
it('auth test', function (): void { expect(true)->toBeTrue(); });
```

## Billing

```php
it('billing test', function (): void { expect(true)->toBeTrue(); });
```

## Excluded

```php
it('legacy test', function (): void { expect(true)->toBeTrue(); });
```
"#,
    );
    let run = |selection: &str| -> BTreeMap<String, String> {
        let asked = Asked {
            selection: Some(selection),
            ..Asked::default()
        };
        let output = asked_output(
            &format!("selection-{}", selection.len()),
            &root,
            &[],
            &[],
            &asked,
            "tests/Criteria.crucible.md",
        );
        let (outcomes, _) = by_id(&frames(&output));
        outcomes
            .into_iter()
            .map(|(id, outcome)| {
                (
                    id.strip_prefix("tests/Criteria.crucible.md#")
                        .unwrap_or(&id)
                        .to_owned(),
                    outcome,
                )
            })
            .collect()
    };
    let by_tag = run(r#"{"tags":["billing"]}"#);
    let by_ref = run(r#"{"refs":["ticket=PROJ-2"]}"#);
    let by_group = run(r#"{"groups":["slow"]}"#);
    let excluded = run(r#"{"exclude_tags":["auth","billing"]}"#);
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(
        by_tag.keys().cloned().collect::<Vec<_>>(),
        vec!["billing::it billing test".to_owned()]
    );
    assert_eq!(
        by_ref.keys().cloned().collect::<Vec<_>>(),
        vec!["billing::it billing test".to_owned()]
    );
    assert_eq!(
        by_group.keys().cloned().collect::<Vec<_>>(),
        vec!["billing::it billing test".to_owned()]
    );
    assert_eq!(
        excluded.keys().cloned().collect::<Vec<_>>(),
        vec!["excluded::it legacy test".to_owned()]
    );
}

#[test]
fn plan_splits_a_document_into_h2_groups_and_h3_steps() {
    let base = scratch("plan");
    let doc = base.join("doc.md");
    std::fs::write(
        &doc,
        "---\n# not a heading\n---\n# Title\n\n```php\nsetup();\n```\n\n## API\n\n```php\na();\n```\n\n### List\n```php\nb();\n```\n#### deep\n### List\n```php\nc();\n```\n\n## API\n~~~\n## fenced\n~~~\n### Only text\n",
    )
    .unwrap();
    let markdown = Path::new(env!("CARGO_MANIFEST_DIR")).join("runner/src/Markdown.php");
    let script = format!(
        "require '{}'; $p = Crucible2\\Runner\\Markdown::plan(file_get_contents('{}')); \
         echo $p['prologue']['start'], '-', $p['prologue']['end'], \"\\n\"; \
         foreach ($p['groups'] as $g) {{ foreach ($g['steps'] as $s) {{ \
         echo $s['id'], ' ', $s['fences'][0]['start'] ?? '-', \"\\n\"; }} }}",
        markdown.display(),
        doc.display()
    );
    let output = std::process::Command::new("php")
        .env("XDEBUG_MODE", "off")
        .arg("-r")
        .arg(script)
        .output()
        .expect("php runs");
    let plan = String::from_utf8(output.stdout).unwrap();
    std::fs::remove_dir_all(&base).unwrap();

    assert_eq!(
        plan,
        "1-9\napi/intro 13\napi/list 18\napi/list-2 23\napi-2/only-text -\n"
    );
}

#[test]
fn a_heading_group_runs_only_its_own_tests() {
    let root = scratch("heading-group");
    std::fs::create_dir_all(root.join("tests")).unwrap();
    let file = "tests/Groups.crucible.md";
    std::fs::write(
        root.join(file),
        r#"# Groups

```php
it('top', fn () => expect(1)->toBe(1));
```

## Alpha

```php
it('a1', fn () => expect(1)->toBe(1));
```

## Beta

```php
it('b1', fn () => expect(1)->toBe(1));
it('b2', fn () => expect(1)->toBe(1))->depends('it a1');
```
"#,
    )
    .unwrap();
    let run = |name: &str, group: &str| {
        let asked = Asked {
            heading_group: Some(group),
            ..Asked::default()
        };
        let out = asked_output(name, &root, &[], &[], &asked, file);
        let frames = frames(&out);
        let pick = |field: &str| -> Vec<(String, String)> {
            frames
                .iter()
                .filter(|frame| frame.event == "test:finish")
                .map(|frame| {
                    let id = frame.payload["id"].as_str().unwrap();
                    let value = frame.payload.get(field).and_then(|v| v.as_str());
                    (
                        id.rsplit("::").next().unwrap().to_owned(),
                        value.unwrap_or_default().to_owned(),
                    )
                })
                .collect()
        };
        (pick("outcome"), left_out(&frames), pick("message"))
    };
    let (alpha, out, _) = run("hg-alpha", "alpha");
    assert_eq!(alpha, vec![("it a1".to_owned(), "pass".to_owned())]);
    assert_eq!(out, 0);
    let (top, _, _) = run("hg-top", "prologue");
    assert_eq!(top, vec![("it top".to_owned(), "pass".to_owned())]);
    let (beta, _, messages) = run("hg-beta", "beta");
    assert_eq!(beta[0], ("it b1".to_owned(), "pass".to_owned()));
    assert_ne!(beta[1].1, "pass");
    assert!(
        messages
            .iter()
            .any(|(_, m)| m.contains("declared in another test file")),
        "{messages:?}"
    );
}

#[test]
fn a_snapshot_save_keeps_what_another_run_of_the_file_saved_meanwhile() {
    let root = scratch("snapshot-merge");
    std::fs::create_dir_all(root.join("tests")).unwrap();
    let snap = root.join("tests/__snapshots__/Merge.crucible.md.snap");
    let path = snap.display().to_string().replace('\\', "/");
    std::fs::write(
        root.join("tests/Merge.crucible.md"),
        format!(
            "# Merge\n\n```php\nit('records beside another run', function (): void {{\n    $dir = dirname('{path}');\n    is_dir($dir) || mkdir($dir, 0o755, true);\n    file_put_contents('{path}', \"// Crucible Snapshot v1\\n\\nexports[\\\"other 1\\\"] = \\\"from another run\\\";\\n\");\n    expect('mine')->toMatchSnapshot('mine');\n}});\n```\n"
        ),
    )
    .unwrap();
    let run = outcomes(&root, "tests/Merge.crucible.md");
    let saved = std::fs::read_to_string(&snap).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(
        run.get("it records beside another run").map(String::as_str),
        Some("pass")
    );
    assert!(
        saved.contains("exports[\"other 1\"] = \"from another run\";"),
        "{saved}"
    );
    assert!(saved.contains("exports[\"mine 1\"] = \"mine\";"), "{saved}");
}
