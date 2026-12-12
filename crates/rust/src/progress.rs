use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use crate::events::EventLog;

use crate::report::{Outcome, Step};

/// The coarse stage a run is in, before any individual test is involved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Selecting,
    Testing,
    Checking,
    Watching,
}

impl Phase {
    pub fn label(self) -> &'static str {
        match self {
            Self::Selecting => "selecting",
            Self::Testing => "testing",
            Self::Checking => "checking",
            Self::Watching => "watching",
        }
    }
}

/// What the live view needs to know. The report is still built by the run
/// thread; these events only observe it.
#[derive(Debug, Clone)]
pub enum Event {
    Phase(Phase),
    Selection(String),
    Executor(String),
    SuiteStarted { total: usize },
    TestFinished { name: String, outcome: Outcome },
    Step(Step),
}

/// The event log, shared by the run thread that feeds it and the caller
/// that starts and finishes it (D-034).
pub type SharedLog = Arc<Mutex<EventLog>>;

/// A send-only handle to the listeners: the live view and the event log.
/// With neither, a plain run pays nothing.
#[derive(Clone, Default)]
pub struct Progress {
    view: Option<Sender<Event>>,
    log: Option<SharedLog>,
}

impl Progress {
    pub fn disabled() -> Self {
        Self::default()
    }

    pub fn new(sender: Sender<Event>) -> Self {
        Self {
            view: Some(sender),
            log: None,
        }
    }

    pub fn with_log(mut self, log: Option<SharedLog>) -> Self {
        self.log = log;
        self
    }

    /// Whether anything listens, so the runner's stream is worth reading.
    pub fn is_live(&self) -> bool {
        self.view.is_some() || self.log.is_some()
    }

    pub fn send(&self, event: Event) {
        if let Some(log) = &self.log
            && let Ok(mut log) = log.lock()
        {
            log.observe(&event);
        }

        if let Some(sender) = &self.view {
            let _ = sender.send(event);
        }
    }

    pub fn phase(&self, phase: Phase) {
        self.send(Event::Phase(phase));
    }

    pub fn step(&self, step: &Step) {
        self.send(Event::Step(step.clone()));
    }
}

/// nextest's human stderr stream, read one line at a time for the whole run.
///
/// After `Summary`, nextest repeats the lines of the slow, flaky and failed
/// tests; those tests already have their cell, so reading stops there (D-029).
#[derive(Debug, Default)]
pub struct NextestStream {
    summarised: bool,
}

impl NextestStream {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn event(&mut self, line: &str) -> Option<Event> {
        if self.summarised {
            return None;
        }

        if line.trim_start().starts_with("Summary ") {
            self.summarised = true;
            return None;
        }

        nextest_event(line)
    }
}

/// One nextest human stderr line. The JSON form is block-buffered when
/// piped, so the human stream is the live one.
///
/// A result carries its `(n/N)` counter. A retried attempt and a `SLOW`
/// notice carry `(───)` and are not results; `SKIP` carries `(───)` and is.
pub fn nextest_event(line: &str) -> Option<Event> {
    let line = line.trim();

    if let Some(rest) = line.strip_prefix("Starting ")
        && let Some(total) = rest.split_whitespace().next()
        && let Ok(total) = total.parse::<usize>()
    {
        return Some(Event::SuiteStarted { total });
    }

    // `TRY 2 PASS [...]`: a retried test, with nextest's abbreviated marks.
    let (outcome, rest) = match line.strip_prefix("TRY ") {
        Some(attempt) => {
            let (mark, rest) = attempt.split_once(' ')?.1.trim_start().split_once(' ')?;
            let outcome = match mark {
                "PASS" => Outcome::Passed,
                "FAIL" | "TMT" | "ABRT" | "SEGV" | "KILL" | "TERM" => Outcome::Failed,
                _ => return None,
            };
            (outcome, rest)
        }
        None => {
            let (mark, rest) = line.split_once(' ')?;
            let outcome = match mark {
                "PASS" | "LEAK" => Outcome::Passed,
                "FAIL" | "LEAK-FAIL" | "TIMEOUT" | "SIGABRT" | "SIGSEGV" | "SIGKILL"
                | "SIGTERM" => Outcome::Failed,
                "SKIP" => Outcome::Skipped,
                _ => return None,
            };
            (outcome, rest)
        }
    };

    // `PASS [   0.028s] ( 1/15) binary test::name`
    if outcome != Outcome::Skipped && !has_counter(rest) {
        return None;
    }

    let name = rest.split_whitespace().last()?.to_string();

    Some(Event::TestFinished { name, outcome })
}

/// Whether `[duration] (n/N)` follows the mark, rather than `(───)`.
fn has_counter(rest: &str) -> bool {
    let Some((_, after)) = rest.split_once(']') else {
        return false;
    };
    let Some(counter) = after.trim_start().strip_prefix('(') else {
        return false;
    };
    let Some((counter, _)) = counter.split_once(')') else {
        return false;
    };
    let Some((done, total)) = counter.split_once('/') else {
        return false;
    };

    done.trim().parse::<usize>().is_ok() && total.trim().parse::<usize>().is_ok()
}

/// One cargo/libtest pretty-output line.
pub fn cargo_event(line: &str) -> Option<Event> {
    let line = line.trim();

    if let Some(rest) = line.strip_prefix("running ")
        && let Some(total) = rest.strip_suffix(" tests")
        && let Ok(total) = total.parse::<usize>()
    {
        return Some(Event::SuiteStarted { total });
    }

    let rest = line.strip_prefix("test ")?;
    let (name, status) = rest.split_once(" ... ")?;
    let outcome = if status.starts_with("ok") {
        Outcome::Passed
    } else if status.starts_with("FAILED") {
        Outcome::Failed
    } else if status.starts_with("ignored") {
        Outcome::Skipped
    } else {
        return None;
    };

    Some(Event::TestFinished {
        name: name.to_string(),
        outcome,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nextest_human_lines_are_read() {
        assert!(matches!(
            nextest_event("Starting 15 tests across 1 binary (83 tests skipped)"),
            Some(Event::SuiteStarted { total: 15 })
        ));
        assert!(matches!(
            nextest_event("PASS [   0.028s] ( 1/15) crate::bin tui::tests::adds"),
            Some(Event::TestFinished {
                outcome: Outcome::Passed,
                name
            }) if name == "tui::tests::adds"
        ));
        assert!(matches!(
            nextest_event("FAIL [   0.028s] ( 2/15) crate::bin tui::tests::fails"),
            Some(Event::TestFinished {
                outcome: Outcome::Failed,
                ..
            })
        ));
        assert!(matches!(
            nextest_event("TIMEOUT [   1.000s] ( 3/15) crate::bin tui::tests::hangs"),
            Some(Event::TestFinished {
                outcome: Outcome::Failed,
                ..
            })
        ));
        assert!(nextest_event("Summary [ 0.1s] 15 tests run: 15 passed").is_none());
    }

    #[test]
    fn cargo_running_and_test_lines_are_read() {
        assert!(matches!(
            cargo_event("running 3 tests"),
            Some(Event::SuiteStarted { total: 3 })
        ));
        assert!(matches!(
            cargo_event("test tests::adds ... ok"),
            Some(Event::TestFinished {
                outcome: Outcome::Passed,
                ..
            })
        ));
        assert!(matches!(
            cargo_event("test tests::fails ... FAILED"),
            Some(Event::TestFinished {
                outcome: Outcome::Failed,
                ..
            })
        ));
        assert!(matches!(
            cargo_event("test tests::later ... ignored"),
            Some(Event::TestFinished {
                outcome: Outcome::Skipped,
                ..
            })
        ));
        assert!(cargo_event("test result: ok. 3 passed").is_none());
    }

    /// Every test result a whole captured nextest run yields, in order.
    fn results(capture: &str) -> Vec<(String, Outcome)> {
        let mut stream = NextestStream::new();

        capture
            .lines()
            .filter_map(|line| match stream.event(line) {
                Some(Event::TestFinished { name, outcome }) => Some((name, outcome)),
                _ => None,
            })
            .collect()
    }

    fn expected(results: &[(&str, Outcome)]) -> Vec<(String, Outcome)> {
        results
            .iter()
            .map(|(name, outcome)| (name.to_string(), *outcome))
            .collect()
    }

    // The fixtures are cargo-nextest 0.9.152's stderr, captured with the
    // arguments `nextest_args` builds, from the `Nextest run ID` line on.
    // Each expected list is that run's own `Summary` line; the default
    // status level prints no line for a skipped test.

    #[test]
    fn a_failing_run_fills_each_test_once() {
        // Summary: 4 tests run: 2 passed (1 slow), 2 failed, 3 skipped
        assert_eq!(
            expected(&[
                ("tests::passes", Outcome::Passed),
                ("tests::flaky", Outcome::Failed),
                ("tests::fails", Outcome::Failed),
                ("tests::slow", Outcome::Passed),
            ]),
            results(include_str!("../tests/fixtures/nextest/default.txt"))
        );
    }

    #[test]
    fn a_retried_run_fills_each_test_once() {
        // Summary: 4 tests run: 3 passed (1 slow, 1 flaky), 1 failed, 3 skipped
        assert_eq!(
            expected(&[
                ("tests::passes", Outcome::Passed),
                ("tests::flaky", Outcome::Passed),
                ("tests::fails", Outcome::Failed),
                ("tests::slow", Outcome::Passed),
            ]),
            results(include_str!("../tests/fixtures/nextest/retries.txt"))
        );
    }

    #[test]
    fn skipped_tests_are_read_when_nextest_prints_them() {
        // Summary: 4 tests run: 2 passed (1 slow), 2 failed, 4 skipped
        assert_eq!(
            expected(&[
                ("crash::segfaults", Outcome::Skipped),
                ("tests::aborts", Outcome::Skipped),
                ("tests::hangs", Outcome::Skipped),
                ("tests::ignored", Outcome::Skipped),
                ("tests::flaky", Outcome::Failed),
                ("tests::passes", Outcome::Passed),
                ("tests::fails", Outcome::Failed),
                ("tests::slow", Outcome::Passed),
            ]),
            results(include_str!("../tests/fixtures/nextest/skips.txt"))
        );
    }

    #[test]
    fn a_timeout_is_a_failure() {
        // Summary: 1 test run: 0 passed, 1 timed out, 6 skipped
        assert_eq!(
            expected(&[("tests::hangs", Outcome::Failed)]),
            results(include_str!("../tests/fixtures/nextest/timeout.txt"))
        );
    }

    #[test]
    fn an_abort_is_a_failure() {
        // Summary: 1 test run: 0 passed, 1 failed, 6 skipped
        assert_eq!(
            expected(&[("tests::aborts", Outcome::Failed)]),
            results(include_str!("../tests/fixtures/nextest/abort.txt"))
        );
    }

    #[test]
    fn a_segfault_is_a_failure() {
        // Summary: 1 test run: 0 passed, 1 failed, 7 skipped
        assert_eq!(
            expected(&[("crash::segfaults", Outcome::Failed)]),
            results(include_str!("../tests/fixtures/nextest/segv.txt"))
        );
    }

    #[test]
    fn a_kill_and_a_term_are_failures() {
        // Summary: 1 test run: 0 passed, 1 failed, 11 skipped (each)
        assert_eq!(
            expected(&[("signals::killed", Outcome::Failed)]),
            results(include_str!("../tests/fixtures/nextest/sig-killed.txt"))
        );
        assert_eq!(
            expected(&[("signals::terminated", Outcome::Failed)]),
            results(include_str!("../tests/fixtures/nextest/sig-terminated.txt"))
        );
    }

    #[test]
    fn a_retried_timeout_is_a_failure() {
        // `TRY 2 TMT`; Summary: 1 test run: 0 passed, 1 timed out, 11 skipped
        assert_eq!(
            expected(&[("tests::hangs", Outcome::Failed)]),
            results(include_str!("../tests/fixtures/nextest/try-timeout.txt"))
        );
    }

    #[test]
    fn a_retried_signal_is_a_failure() {
        // `TRY 2 ABRT`, `SEGV`, `KILL`, `TERM`; each Summary: 0 passed, 1 failed
        for (capture, name) in [
            (
                include_str!("../tests/fixtures/nextest/try-signal.txt"),
                "tests::aborts",
            ),
            (
                include_str!("../tests/fixtures/nextest/try-segfaults.txt"),
                "crash::segfaults",
            ),
            (
                include_str!("../tests/fixtures/nextest/try-killed.txt"),
                "signals::killed",
            ),
            (
                include_str!("../tests/fixtures/nextest/try-terminated.txt"),
                "signals::terminated",
            ),
        ] {
            assert_eq!(
                expected(&[(name, Outcome::Failed)]),
                results(capture),
                "{name}"
            );
        }
    }

    #[test]
    fn a_leak_is_a_pass() {
        // Summary: 1 test run: 1 passed (1 leaky), 8 skipped
        assert_eq!(
            expected(&[("leak::leaks", Outcome::Passed)]),
            results(include_str!("../tests/fixtures/nextest/leak.txt"))
        );
    }

    #[test]
    fn a_leak_configured_to_fail_is_a_failure() {
        // Summary: 1 test run: 0 passed, 1 failed (1 due to being leaky), 8 skipped
        assert_eq!(
            expected(&[("leak::leaks", Outcome::Failed)]),
            results(include_str!("../tests/fixtures/nextest/leakfail.txt"))
        );
    }
}
