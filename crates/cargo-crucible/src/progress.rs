use std::sync::mpsc::Sender;

use crate::report::Step;

/// The coarse stage a run is in, before any individual test is involved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Selecting,
    Testing,
    Checking,
}

impl Phase {
    pub fn label(self) -> &'static str {
        match self {
            Self::Selecting => "selecting",
            Self::Testing => "testing",
            Self::Checking => "checking",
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
