//! Reports written from a run's tests as they finish: TeamCity service
//! messages, the testdox documentation and the Open Test Reporting log, in
//! PHP Crucible's shapes.
//!
//! A test's outcome is its word in `rules.json`: `pass`, `fail`, `error`,
//! `skip`, `incomplete`, `risky`. A word the rules do not hold, such as a
//! check whose tool is missing, is read as a failure of its own name, so a
//! report never passes what it does not know. `incomplete` and `risky` are
//! written as PHP Crucible writes them: TeamCity ignores both, the OTR log
//! skips an incomplete test and aborts a risky one, and testdox marks a
//! risky test as run.

pub mod clover;
pub mod coverage_xml;
mod escape;
mod pdf;
pub mod plugins;
pub mod run;

use std::collections::HashMap;
use std::io::Write;
use std::time::SystemTime;

use crucible_events::timestamp;

use escape::xml;

/// A reader of the run's tests.
pub trait Reader: Send {
    fn start(&mut self, _now: SystemTime, _crucible: &str) {}
    /// A test finished as `outcome`, its word in the rules.
    fn test(&mut self, _now: SystemTime, _name: &str, _outcome: &str) {}
    /// A test of the run passed only on a retry.
    fn flaky(&mut self) {}
    fn finish(&mut self, _now: SystemTime, _seconds: f64) {}
}

pub type Output = Box<dyn Write + Send>;

/// How a report reads an outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Pass,
    Fail,
    Error,
    Skip,
    Incomplete,
    Risky,
    /// A word the rules do not hold.
    Other,
}

fn kind(outcome: &str) -> Kind {
    match outcome {
        "pass" => Kind::Pass,
        "fail" => Kind::Fail,
        "error" => Kind::Error,
        "skip" => Kind::Skip,
        "incomplete" => Kind::Incomplete,
        "risky" => Kind::Risky,
        _ => Kind::Other,
    }
}

#[derive(Default)]
struct Counts {
    pass: usize,
    fail: usize,
    error: usize,
    skip: usize,
    incomplete: usize,
    risky: usize,
    other: usize,
}

impl Counts {
    fn add(&mut self, kind: Kind) {
        match kind {
            Kind::Pass => self.pass += 1,
            Kind::Fail => self.fail += 1,
            Kind::Error => self.error += 1,
            Kind::Skip => self.skip += 1,
            Kind::Incomplete => self.incomplete += 1,
            Kind::Risky => self.risky += 1,
            Kind::Other => self.other += 1,
        }
    }
}

/// The word a message gives an outcome.
fn word(outcome: &str) -> &str {
    match kind(outcome) {
        Kind::Pass => "passed",
        Kind::Fail => "failed",
        Kind::Error => "errored",
        Kind::Skip => "skipped",
        Kind::Incomplete | Kind::Risky | Kind::Other => outcome,
    }
}

/// A test's section and its own name: `cart::tests::adds` is `adds` in
/// `cart::tests`; `src/lib.rs - three (line 12)` is `three (line 12)` in
/// `src/lib.rs`; `tests/A.crucible.md::it adds` is `it adds` in its file, cut
/// at the file, so a name holding `::` or ` - ` keeps them.
pub fn split(name: &str) -> (&str, &str) {
    const FILE: &str = ".crucible.md::";
    if let Some(at) = name.find(FILE) {
        let end = at + FILE.len() - 2;
        return (&name[..end], &name[end + 2..]);
    }
    name.split_once(" - ")
        .or_else(|| name.rsplit_once("::"))
        .unwrap_or(("", name))
}

/// This machine's name, as `hostname` prints it, for the Open Test Reporting
/// log's infrastructure; `unknown` when it cannot be read.
pub fn host_name() -> String {
    std::process::Command::new("hostname")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .filter(|host| !host.is_empty())
        .unwrap_or_else(|| "unknown".to_string())
}

/// This machine's system, as the Open Test Reporting log names it.
pub fn system() -> &'static str {
    match std::env::consts::OS {
        "linux" => "Linux",
        "macos" => "Darwin",
        "windows" => "Windows",
        other => other,
    }
}

/// A test's section and own name: its file where `locations` knows it, as
/// PHP Crucible groups by file, else `split`'s.
fn placed(locations: &HashMap<String, (String, usize)>, name: &str) -> (String, String) {
    let (section, test) = split(name);
    match locations.get(name) {
        Some((file, _)) => (file.clone(), test.to_string()),
        None => (section.to_string(), test.to_string()),
    }
}

/// PHP's `PrettyName::ofTest`: words split at capitals and underscores,
/// lower-cased, the first capitalised; a leading `test` dropped.
pub fn pretty(name: &str) -> String {
    let name = match name.strip_prefix("test") {
        Some(rest) if !rest.is_empty() => {
            let mut chars = rest.chars();
            chars
                .next()
                .map(|first| first.to_lowercase().chain(chars).collect::<String>())
                .unwrap_or_default()
        }
        _ => name.to_string(),
    };
    let mut words = Vec::new();
    let mut word = String::new();
    for c in name.chars() {
        if c == '_' || c.is_uppercase() {
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
            if c == '_' {
                continue;
            }
        }
        word.extend(c.to_lowercase());
    }
    if !word.is_empty() {
        words.push(word);
    }
    let sentence = words.join(" ");
    let mut chars = sentence.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or(sentence)
}

/// TeamCity service messages: a `flowId` on every message, a suite per
/// section, `locationHint` from the test's file and line.
pub struct TeamCity {
    out: Output,
    flow: String,
    locations: HashMap<String, (String, usize)>,
    count: Option<usize>,
    open: Option<String>,
}

impl TeamCity {
    pub fn new(
        out: Output,
        flow: String,
        locations: HashMap<String, (String, usize)>,
        count: Option<usize>,
    ) -> Self {
        Self {
            out,
            flow,
            locations,
            count,
            open: None,
        }
    }

    fn message(&mut self, name: &str, attributes: &[(&str, &str)]) {
        let escape = |value: &str| {
            value
                .replace('|', "||")
                .replace('\'', "|'")
                .replace('\n', "|n")
                .replace('\r', "|r")
                .replace('[', "|[")
                .replace(']', "|]")
        };
        let mut line = format!("##teamcity[{name}");
        for (key, value) in attributes.iter().chain([&("flowId", self.flow.as_str())]) {
            line.push_str(&format!(" {key}='{}'", escape(value)));
        }
        line.push_str("]\n");
        let _ = self.out.write_all(line.as_bytes());
        let _ = self.out.flush();
    }

    fn close(&mut self) {
        if let Some(open) = self.open.take() {
            self.message("testSuiteFinished", &[("name", &open)]);
        }
    }
}

impl Reader for TeamCity {
    fn start(&mut self, _now: SystemTime, _crucible: &str) {
        if let Some(count) = self.count.filter(|count| *count > 0) {
            self.message("testCount", &[("count", &count.to_string())]);
        }
        self.message("testSuiteStarted", &[("name", "Crucible")]);
    }

    fn test(&mut self, _now: SystemTime, name: &str, outcome: &str) {
        let (section, test) = placed(&self.locations, name);
        let (section, test) = (section.as_str(), test.as_str());
        if self.open.as_deref() != Some(section) {
            self.close();
            match self.locations.get(name) {
                Some((file, _)) => {
                    let hint = format!("file://{file}");
                    self.message(
                        "testSuiteStarted",
                        &[("name", section), ("locationHint", &hint)],
                    );
                }
                None => self.message("testSuiteStarted", &[("name", section)]),
            }
            self.open = Some(section.to_string());
        }
        let hint = self
            .locations
            .get(name)
            .map(|(file, line)| format!("file://{file}:{line}"));
        let mut started = vec![("name", test)];
        if let Some(hint) = &hint {
            started.push(("locationHint", hint));
        }
        self.message("testStarted", &started);
        match kind(outcome) {
            Kind::Fail | Kind::Error | Kind::Other => self.message(
                "testFailed",
                &[
                    ("name", test),
                    ("message", word(outcome)),
                    ("details", ""),
                    ("duration", "0"),
                ],
            ),
            Kind::Skip | Kind::Incomplete | Kind::Risky => self.message(
                "testIgnored",
                &[
                    ("name", test),
                    ("message", word(outcome)),
                    ("duration", "0"),
                ],
            ),
            Kind::Pass => {}
        }
        self.message("testFinished", &[("name", test), ("duration", "0")]);
    }

    fn finish(&mut self, _now: SystemTime, _seconds: f64) {
        self.close();
        self.message("testSuiteFinished", &[("name", "Crucible")]);
    }
}

/// The Open Test Reporting event log, in the core schema.
pub struct Otr {
    out: Output,
    host: String,
    system: String,
    next: u64,
}

impl Otr {
    pub fn new(out: Output, host: String, system: String) -> Self {
        Self {
            out,
            host,
            system,
            next: 1,
        }
    }
}

impl Reader for Otr {
    fn start(&mut self, now: SystemTime, crucible: &str) {
        let _ = write!(
            self.out,
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <e:events xmlns=\"https://schemas.opentest4j.org/reporting/core/0.2.0\" \
             xmlns:e=\"https://schemas.opentest4j.org/reporting/events/0.2.0\">\n  \
             <infrastructure>\n    <hostName>{}</hostName>\n    \
             <operatingSystem>{}</operatingSystem>\n  </infrastructure>\n  \
             <!-- crucible {}, run started {} -->\n",
            xml(&self.host),
            xml(&self.system),
            xml(crucible),
            timestamp(now),
        );
    }

    fn test(&mut self, now: SystemTime, name: &str, outcome: &str) {
        // A test is seen when it finishes: it starts and finishes at once.
        let id = self.next;
        self.next += 1;
        let time = timestamp(now);
        // The schema's five statuses. A risky test passed its assertions and
        // failed its conditions, which is what ABORTED means.
        let status = match kind(outcome) {
            Kind::Pass => "SUCCESSFUL",
            Kind::Fail => "FAILED",
            Kind::Error => "ERRORED",
            Kind::Skip | Kind::Incomplete => "SKIPPED",
            Kind::Risky | Kind::Other => "ABORTED",
        };
        let _ = write!(
            self.out,
            "  <e:started id=\"{id}\" name=\"{}\" time=\"{time}\"/>\n  \
             <e:finished id=\"{id}\" time=\"{time}\">\n    \
             <result status=\"{status}\"></result>\n  </e:finished>\n",
            xml(name),
        );
    }

    fn finish(&mut self, _now: SystemTime, _seconds: f64) {
        let _ = self.out.write_all(b"</e:events>\n");
        let _ = self.out.flush();
    }
}

/// Where the testdox documentation goes.
#[derive(Default)]
pub struct TestDoxTargets {
    pub text: Option<Output>,
    pub html: Option<Output>,
    pub summary: Option<Output>,
}

/// The testdox documentation, written when the run finishes.
pub struct TestDox {
    targets: TestDoxTargets,
    locations: HashMap<String, (String, usize)>,
    tests: Vec<(String, String)>,
    flaky: bool,
}

type Sections = Vec<(String, Vec<(String, Kind)>)>;

impl TestDox {
    pub fn new(targets: TestDoxTargets) -> Self {
        Self {
            targets,
            locations: HashMap::new(),
            tests: Vec::new(),
            flaky: false,
        }
    }

    /// Each test's file and line, which names its section.
    pub fn with_locations(mut self, locations: HashMap<String, (String, usize)>) -> Self {
        self.locations = locations;
        self
    }

    /// The tests by section, in the order each section first ran, and their
    /// outcome counts.
    fn model(&self) -> (Sections, Counts) {
        let mut sections: Sections = Vec::new();
        let mut index: HashMap<String, usize> = HashMap::new();
        let mut counts = Counts::default();
        for (name, outcome) in &self.tests {
            let (section, test) = placed(&self.locations, name);
            let kind = kind(outcome);
            counts.add(kind);
            let pretty = pretty(&test);
            match index.get(&section) {
                Some(&at) => sections[at].1.push((pretty, kind)),
                None => {
                    index.insert(section.clone(), sections.len());
                    sections.push((section, vec![(pretty, kind)]));
                }
            }
        }
        (sections, counts)
    }

    fn summary(&self, counts: &Counts, seconds: f64) -> String {
        format!(
            "Tests: {}. Passed: {}, Failed: {}, Errors: {}, Skipped: {}, Incomplete: {}, Risky: {}. Time: {seconds:.3}s\n",
            self.tests.len(),
            counts.pass,
            counts.fail + counts.other,
            counts.error,
            counts.skip,
            counts.incomplete,
            counts.risky,
        )
    }

    fn text(sections: &Sections) -> String {
        let mut text = String::new();
        for (section, tests) in sections {
            text.push_str(section);
            text.push('\n');
            for (test, kind) in tests {
                // A risky test ran its body to the end, so it reads as run.
                let mark = if matches!(kind, Kind::Pass | Kind::Risky) {
                    'x'
                } else {
                    ' '
                };
                text.push_str(&format!(" [{mark}] {test}\n"));
            }
            text.push('\n');
        }
        text
    }

    fn html(&self, sections: &Sections, counts: &Counts, seconds: f64) -> String {
        let failed = counts.fail + counts.error + counts.other > 0;
        let (tone, verdict) = if failed {
            ("danger", "FAILED")
        } else if self.flaky {
            ("caution", "FLAKY")
        } else {
            ("success", "OK")
        };
        let mut body = String::new();
        for (section, tests) in sections {
            body.push_str(&format!("<h2>{}</h2>\n<ul>\n", xml(section)));
            for (test, kind) in tests {
                let (class, mark) = match kind {
                    Kind::Pass => ("passed", "✔"),
                    Kind::Fail | Kind::Error | Kind::Other => ("failed", "✘"),
                    Kind::Skip => ("skipped", "↩"),
                    Kind::Incomplete => ("skipped", "∅"),
                    Kind::Risky => ("skipped", "☢"),
                };
                body.push_str(&format!(
                    "  <li class=\"{class}\"><span class=\"mark\">{mark}</span> {}</li>\n",
                    xml(test)
                ));
            }
            body.push_str("</ul>\n");
        }
        format!(
            "<!DOCTYPE html>\n<html lang=\"en\">\n<head><meta charset=\"utf-8\"><title>Crucible test documentation</title><style>{STYLE}</style></head>\n<body>\n<h1>Test documentation <span class=\"badge {tone}\">{verdict}</span></h1>\n{body}<pre>{}</pre>\n</body>\n</html>\n",
            xml(&self.summary(counts, seconds))
        )
    }
}

/// PHP Crucible's testdox page style.
const STYLE: &str = "body { font-family: ui-monospace, SFMono-Regular, Menlo, monospace; margin: 2rem; color: #1a1a1a; background: #fff; } \
h1 { font-size: 1.2rem; } h2 { font-size: 1rem; margin-bottom: .25rem; } \
h1 { display: flex; align-items: center; gap: .45rem; } \
ul { list-style: none; padding-left: 1rem; margin-top: 0; } \
li { padding: .1rem 0; font-size: .9rem; } \
li.passed .mark { color: #2f6f31; } li.failed .mark { color: #a12a2a; } \
li.skipped .mark { color: #8a6d1f; } \
.badge { font-size: .85rem; font-weight: 700; color: #fff; padding: .15rem .55rem; } \
.badge.success { background: #2e7d32; } .badge.caution { background: #b36b00; } .badge.danger { background: #c62828; } \
pre { background: #f6f6f6; padding: .75rem; font-size: .85rem; }";

impl Reader for TestDox {
    fn test(&mut self, _now: SystemTime, name: &str, outcome: &str) {
        self.tests.push((name.to_string(), outcome.to_string()));
    }

    fn flaky(&mut self) {
        self.flaky = true;
    }

    fn finish(&mut self, _now: SystemTime, seconds: f64) {
        let (sections, counts) = self.model();
        let text = self.targets.text.is_some().then(|| Self::text(&sections));
        let html = self
            .targets
            .html
            .is_some()
            .then(|| self.html(&sections, &counts, seconds));
        let summary = self.summary(&counts, seconds);
        for (target, content) in [
            (&mut self.targets.text, text),
            (&mut self.targets.html, html),
            (&mut self.targets.summary, Some(summary)),
        ] {
            if let (Some(target), Some(content)) = (target, content) {
                let _ = target.write_all(content.as_bytes());
                let _ = target.flush();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, UNIX_EPOCH};

    #[derive(Clone, Default)]
    struct Shared(Arc<Mutex<Vec<u8>>>);

    impl Write for Shared {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().expect("lock").extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Shared {
        fn text(&self) -> String {
            String::from_utf8(self.0.lock().expect("lock").clone()).expect("utf8")
        }
    }

    fn at(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(1_765_000_000 + seconds)
    }

    // The run cargo-crucible's readers.rs feeds its readers, in the rules' words.
    fn feed(reader: &mut dyn Reader) {
        reader.start(at(0), "0.1.6");
        reader.test(at(1), "cart::tests::adds_two_lines", "pass");
        reader.test(at(2), "cart::tests::breaks", "fail");
        reader.test(at(3), "src/lib.rs - three (line 12)", "skip");
        reader.finish(at(4), 4.0);
    }

    // A run with the two outcomes cargo-crucible's readers have no word for.
    fn feed_the_rest(reader: &mut dyn Reader) {
        reader.start(at(0), "0.1.0");
        reader.test(at(1), "tests/A.crucible.md::it waits", "incomplete");
        reader.test(at(2), "tests/A.crucible.md::it asserts nothing", "risky");
        reader.test(at(3), "tests/A.crucible.md::it throws", "error");
        reader.finish(at(4), 1.5);
    }

    #[test]
    fn a_name_splits_into_its_section_and_its_test() {
        assert_eq!(("cart::tests", "adds"), split("cart::tests::adds"));
        assert_eq!(("", "adds"), split("adds"));
        assert_eq!(
            ("src/lib.rs", "three (line 12)"),
            split("src/lib.rs - three (line 12)")
        );
        assert_eq!(
            ("tests/A.crucible.md", "it adds"),
            split("tests/A.crucible.md::it adds")
        );
    }

    #[test]
    fn a_test_name_reads_as_a_sentence() {
        assert_eq!("Adds two lines", pretty("adds_two_lines"));
        assert_eq!("Adds two lines", pretty("testAddsTwoLines"));
        assert_eq!("Three (line 12)", pretty("three (line 12)"));
        assert_eq!("Test", pretty("test"));
    }

    #[test]
    fn teamcity_messages_carry_the_flow_the_suite_and_the_location() {
        let out = Shared::default();
        let locations = HashMap::from([
            (
                "cart::tests::adds_two_lines".to_string(),
                ("src/cart.rs".to_string(), 9),
            ),
            (
                "cart::tests::breaks".to_string(),
                ("src/cart.rs".to_string(), 14),
            ),
        ]);
        let mut reader = TeamCity::new(Box::new(out.clone()), "42".to_string(), locations, Some(3));
        feed(&mut reader);

        assert_eq!(
            "\
##teamcity[testCount count='3' flowId='42']
##teamcity[testSuiteStarted name='Crucible' flowId='42']
##teamcity[testSuiteStarted name='src/cart.rs' locationHint='file://src/cart.rs' flowId='42']
##teamcity[testStarted name='adds_two_lines' locationHint='file://src/cart.rs:9' flowId='42']
##teamcity[testFinished name='adds_two_lines' duration='0' flowId='42']
##teamcity[testStarted name='breaks' locationHint='file://src/cart.rs:14' flowId='42']
##teamcity[testFailed name='breaks' message='failed' details='' duration='0' flowId='42']
##teamcity[testFinished name='breaks' duration='0' flowId='42']
##teamcity[testSuiteFinished name='src/cart.rs' flowId='42']
##teamcity[testSuiteStarted name='src/lib.rs' flowId='42']
##teamcity[testStarted name='three (line 12)' flowId='42']
##teamcity[testIgnored name='three (line 12)' message='skipped' duration='0' flowId='42']
##teamcity[testFinished name='three (line 12)' duration='0' flowId='42']
##teamcity[testSuiteFinished name='src/lib.rs' flowId='42']
##teamcity[testSuiteFinished name='Crucible' flowId='42']
",
            out.text()
        );
    }

    #[test]
    fn teamcity_ignores_an_incomplete_and_a_risky_test_and_fails_an_error() {
        let out = Shared::default();
        let mut reader =
            TeamCity::new(Box::new(out.clone()), "7".to_string(), HashMap::new(), None);
        feed_the_rest(&mut reader);

        let text = out.text();
        assert!(text.contains("##teamcity[testIgnored name='it waits' message='incomplete' duration='0' flowId='7']"), "{text}");
        assert!(text.contains("##teamcity[testIgnored name='it asserts nothing' message='risky' duration='0' flowId='7']"), "{text}");
        assert!(text.contains("##teamcity[testFailed name='it throws' message='errored' details='' duration='0' flowId='7']"), "{text}");
        assert!(
            text.contains("##teamcity[testSuiteStarted name='tests/A.crucible.md' flowId='7']"),
            "{text}"
        );
    }

    #[test]
    fn a_word_the_rules_do_not_hold_fails_under_its_own_name() {
        let out = Shared::default();
        let mut reader =
            TeamCity::new(Box::new(out.clone()), "1".to_string(), HashMap::new(), None);
        reader.test(at(0), "cpd", "missing");
        assert!(
            out.text()
                .contains("testFailed name='cpd' message='missing' details=''"),
            "{}",
            out.text()
        );
    }

    #[test]
    fn teamcity_escapes_its_values() {
        let out = Shared::default();
        let mut reader =
            TeamCity::new(Box::new(out.clone()), "1".to_string(), HashMap::new(), None);
        reader.test(at(0), "it's [a]|b", "pass");

        assert!(
            out.text().contains("name='it|'s |[a|]||b'"),
            "{}",
            out.text()
        );
    }

    #[test]
    fn the_otr_log_is_the_core_schemas_event_stream() {
        let out = Shared::default();
        let mut reader = Otr::new(
            Box::new(out.clone()),
            "host".to_string(),
            "Linux".to_string(),
        );
        feed(&mut reader);

        let text = out.text();
        assert!(text.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<e:events xmlns=\"https://schemas.opentest4j.org/reporting/core/0.2.0\" xmlns:e=\"https://schemas.opentest4j.org/reporting/events/0.2.0\">\n  <infrastructure>\n    <hostName>host</hostName>\n    <operatingSystem>Linux</operatingSystem>\n  </infrastructure>\n  <!-- crucible 0.1.6, run started 2025-12-06T05:46:40.000000+00:00 -->\n"), "{text}");
        assert!(text.contains("  <e:started id=\"1\" name=\"cart::tests::adds_two_lines\" time=\"2025-12-06T05:46:41.000000+00:00\"/>\n  <e:finished id=\"1\" time=\"2025-12-06T05:46:41.000000+00:00\">\n    <result status=\"SUCCESSFUL\"></result>\n  </e:finished>\n"), "{text}");
        assert!(text.contains("<e:started id=\"2\""), "{text}");
        assert!(text.contains("<result status=\"FAILED\">"), "{text}");
        assert!(text.contains("<result status=\"SKIPPED\">"), "{text}");
        assert!(text.ends_with("</e:events>\n"), "{text}");
    }

    #[test]
    fn the_otr_log_skips_an_incomplete_test_and_aborts_a_risky_one() {
        let out = Shared::default();
        let mut reader = Otr::new(Box::new(out.clone()), "h".to_string(), "s".to_string());
        feed_the_rest(&mut reader);

        let text = out.text();
        let statuses: Vec<&str> = text
            .split("status=\"")
            .skip(1)
            .filter_map(|rest| rest.split('"').next())
            .collect();
        assert_eq!(vec!["SKIPPED", "ABORTED", "ERRORED"], statuses);
    }

    /// A testdox reader writing its text, page and summary where the test reads them.
    fn testdox() -> (Shared, Shared, Shared, TestDox) {
        let (text, html, summary) = (Shared::default(), Shared::default(), Shared::default());
        let reader = TestDox::new(TestDoxTargets {
            text: Some(Box::new(text.clone())),
            html: Some(Box::new(html.clone())),
            summary: Some(Box::new(summary.clone())),
        });
        (text, html, summary, reader)
    }

    #[test]
    fn testdox_writes_its_text_its_page_and_its_summary() {
        let (text, html, summary, reader) = testdox();
        let mut reader = reader.with_locations(HashMap::from([(
            "cart::tests::adds_two_lines".to_string(),
            ("src/cart.rs".to_string(), 9),
        )]));
        feed(&mut reader);

        // A section is the test's file where it is known, its module where not.
        assert_eq!(
            "src/cart.rs\n [x] Adds two lines\n\ncart::tests\n [ ] Breaks\n\nsrc/lib.rs\n [ ] Three (line 12)\n\n",
            text.text()
        );
        assert_eq!(
            "Tests: 3. Passed: 1, Failed: 1, Errors: 0, Skipped: 1, Incomplete: 0, Risky: 0. Time: 4.000s\n",
            summary.text()
        );
        let page = html.text();
        assert!(page.starts_with("<!DOCTYPE html>"), "{page}");
        assert!(
            page.contains("<h1>Test documentation <span class=\"badge danger\">FAILED</span></h1>"),
            "{page}"
        );
        assert!(page.contains("<h2>src/cart.rs</h2>\n<ul>\n  <li class=\"passed\"><span class=\"mark\">✔</span> Adds two lines</li>\n</ul>\n<h2>cart::tests</h2>\n<ul>\n  <li class=\"failed\"><span class=\"mark\">✘</span> Breaks</li>\n</ul>\n"), "{page}");
        assert!(
            page.contains(
                "<li class=\"skipped\"><span class=\"mark\">↩</span> Three (line 12)</li>"
            ),
            "{page}"
        );
        assert!(page.contains("<pre>Tests: 3. Passed: 1"), "{page}");
    }

    #[test]
    fn testdox_counts_and_marks_an_incomplete_and_a_risky_test() {
        let (text, html, summary, mut reader) = testdox();
        feed_the_rest(&mut reader);

        assert_eq!(
            "tests/A.crucible.md\n [ ] It waits\n [x] It asserts nothing\n [ ] It throws\n\n",
            text.text()
        );
        assert_eq!(
            "Tests: 3. Passed: 0, Failed: 0, Errors: 1, Skipped: 0, Incomplete: 1, Risky: 1. Time: 1.500s\n",
            summary.text()
        );
        let page = html.text();
        assert!(
            page.contains("<li class=\"skipped\"><span class=\"mark\">∅</span> It waits</li>"),
            "{page}"
        );
        assert!(
            page.contains(
                "<li class=\"skipped\"><span class=\"mark\">☢</span> It asserts nothing</li>"
            ),
            "{page}"
        );
        assert!(
            page.contains("<li class=\"failed\"><span class=\"mark\">✘</span> It throws</li>"),
            "{page}"
        );
    }

    #[test]
    fn a_run_with_a_flaky_test_and_no_failure_is_flaky() {
        let html = Shared::default();
        let mut reader = TestDox::new(TestDoxTargets {
            html: Some(Box::new(html.clone())),
            ..TestDoxTargets::default()
        });
        reader.test(at(1), "cart::adds", "pass");
        reader.flaky();
        reader.finish(at(2), 1.0);

        assert!(
            html.text()
                .contains("<span class=\"badge caution\">FLAKY</span>"),
            "{}",
            html.text()
        );
    }

    #[test]
    fn a_crucible_md_id_is_cut_at_its_file() {
        assert_eq!(
            ("tests/Cart.crucible.md", "Cart::add > keeps - the total"),
            split("tests/Cart.crucible.md::Cart::add > keeps - the total")
        );
        assert_eq!(("cart::tests", "adds"), split("cart::tests::adds"));
        assert_eq!(
            ("docs/a.crucible.md", "Foo::bar (line 3)"),
            split("docs/a.crucible.md - Foo::bar (line 3)")
        );
    }
}
