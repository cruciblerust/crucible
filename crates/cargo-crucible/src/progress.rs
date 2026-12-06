use std::sync::mpsc::Sender;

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

/// A send-only handle. `Disabled` makes plain runs pay nothing for the TUI.
#[derive(Clone)]
pub struct Progress(Option<Sender<Event>>);

impl Progress {
    pub fn disabled() -> Self {
        Self(None)
    }

    pub fn new(sender: Sender<Event>) -> Self {
        Self(Some(sender))
    }

    pub fn is_live(&self) -> bool {
        self.0.is_some()
    }

    pub fn send(&self, event: Event) {
        if let Some(sender) = &self.0 {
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

/// One nextest human stderr line. The JSON form is block-buffered when
/// piped, so the human stream is the live one.
pub fn nextest_event(line: &str) -> Option<Event> {
    let line = line.trim();

    if let Some(rest) = line.strip_prefix("Starting ")
        && let Some(total) = rest.split_whitespace().next()
        && let Ok(total) = total.parse::<usize>()
    {
        return Some(Event::SuiteStarted { total });
    }

    let (mark, rest) = line.split_once(' ')?;
    let outcome = match mark {
        "PASS" | "SLOW" => Outcome::Passed,
        "FAIL" | "LEAK" | "TIMEOUT" | "ABORT" => Outcome::Failed,
        "SKIP" => Outcome::Skipped,
        _ => return None,
    };

    // `PASS [   0.028s] ( 1/15) binary test::name`
    let name = rest.split_whitespace().last()?.to_string();

    Some(Event::TestFinished { name, outcome })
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
}
