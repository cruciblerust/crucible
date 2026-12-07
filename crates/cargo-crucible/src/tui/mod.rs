mod capabilities;
mod presenter;
mod raw;
mod screen;
mod terminal;
mod view;

use std::io::Write;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};

pub use capabilities::Capabilities;

use crate::Cli;
use crate::progress::{Event, Phase, Progress};
use crate::report::Report;
use crate::watch::snapshot;

use presenter::{FullscreenPresenter, InlinePresenter};
use terminal::SystemTerminal;
use view::ActiveView;

pub use view::ViewKind;

enum Presenter {
    Inline(InlinePresenter),
    Fullscreen(FullscreenPresenter),
}

struct Session {
    terminal: SystemTerminal,
    presenter: Presenter,
    raw: Option<raw::RawMode>,
    finished: bool,
}

impl Session {
    fn open(fullscreen: bool) -> Result<Self> {
        let mut terminal = SystemTerminal::open()?;

        let raw = Some(raw::RawMode::enable()?);

        let presenter = if fullscreen {
            let fullscreen = FullscreenPresenter::new();
            terminal.write(fullscreen.begin())?;
            Presenter::Fullscreen(fullscreen)
        } else {
            Presenter::Inline(InlinePresenter::new())
        };

        Ok(Self {
            terminal,
            presenter,
            raw,
            finished: false,
        })
    }

    fn draw(&mut self, view: &ActiveView, color: bool) -> Result<()> {
        let (rows, columns) = SystemTerminal::size();
        let screen = view.draw(columns, rows, color);

        let frame = match &mut self.presenter {
            Presenter::Inline(presenter) => presenter.present(&screen, color),
            Presenter::Fullscreen(presenter) => presenter.present(&screen, color),
        };

        self.terminal.write(&frame)
    }

    fn finish(&mut self) -> Result<()> {
        if self.finished {
            return Ok(());
        }
        self.finished = true;

        let frame = match &mut self.presenter {
            Presenter::Inline(presenter) => presenter.finish(),
            Presenter::Fullscreen(presenter) => presenter.finish().to_string(),
        };

        self.terminal.write(&frame)?;

        if let Some(raw) = &mut self.raw {
            raw.disable();
        }

        self.terminal.restore();

        Ok(())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Err(error) = self.finish() {
            eprintln!("crucible: could not restore the terminal: {error:#}");
        }
    }
}

fn install_panic_restore() {
    let previous = std::panic::take_hook();

    std::panic::set_hook(Box::new(move |info| {
        let mut out = std::io::stdout();
        let _ = out.write_all(b"\x1b[?25h\x1b[?1049l");
        let _ = out.flush();
        previous(info);
    }));
}

/// When the view may draw its next frame (D-028).
#[derive(Debug, Default)]
struct Frames {
    last: Option<Instant>,
}

impl Frames {
    /// Whether a frame is due at `now`; a frame that is due is counted as drawn.
    /// Events are still applied as they arrive; only the drawing waits.
    fn due(&mut self, now: Instant) -> bool {
        if let Some(last) = self.last
            && now.saturating_duration_since(last) < Duration::from_millis(80)
        {
            return false;
        }

        self.last = Some(now);
        true
    }
}

/// Run `work` on a worker thread while the inline view redraws the current
/// phase and the events already completed. The returned report is the real
/// one; the view only observed it.
pub fn run<F>(
    capabilities: Capabilities,
    kind: ViewKind,
    fullscreen: bool,
    work: F,
) -> Result<Report>
where
    F: FnOnce(Progress) -> Result<Report> + Send + 'static,
{
    let (sender, receiver) = mpsc::channel();
    let progress = Progress::new(sender);
    let worker = thread::spawn(move || work(progress));

    if fullscreen {
        install_panic_restore();
    }

    let mut session = Session::open(fullscreen)?;
    let mut view = ActiveView::new(kind);

    #[cfg(any(unix, windows))]
    let keys = Some(raw::spawn_input());
    #[cfg(not(any(unix, windows)))]
    let keys: Option<std::sync::mpsc::Receiver<raw::Key>> = None;

    let mut frames = Frames::default();
    session.draw(&view, capabilities.color)?;

    loop {
        match receiver.recv_timeout(Duration::from_millis(80)) {
            Ok(event) => view.apply(event),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }

        if let Some(keys) = &keys {
            while let Ok(key) = keys.try_recv() {
                match key {
                    raw::Key::Quit => {
                        session.finish()?;
                        std::process::exit(0);
                    }
                    raw::Key::Interrupt => {
                        session.finish()?;
                        std::process::exit(130);
                    }
                    raw::Key::Rerun | raw::Key::All | raw::Key::LastFailed | raw::Key::Unknown => {}
                }
            }
        }

        if frames.due(Instant::now()) {
            session.draw(&view, capabilities.color)?;
        }
    }

    // The last events may have arrived inside the window; the frame left on
    // screen is the finished one.
    session.draw(&view, capabilities.color)?;
    session.finish()?;

    worker
        .join()
        .map_err(|_| anyhow!("the live view worker panicked"))?
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;

    #[test]
    fn watch_selection_modes_clear_the_narrowing() {
        let base = Cli::try_parse_from(["cargo-crucible", "--related", "src/lib.rs"])
            .expect("related selection");

        let all = selection_cli(&base, SelectionMode::All);
        assert!(all.changed.is_none());
        assert!(all.related.is_empty());
        assert!(!all.last_failed);

        let last = selection_cli(&base, SelectionMode::LastFailed);
        assert!(last.changed.is_none());
        assert!(last.related.is_empty());
        assert!(last.last_failed);

        let current = selection_cli(&base, SelectionMode::Current);
        assert_eq!(vec!["src/lib.rs".to_string()], current.related);
    }

    #[test]
    fn the_first_frame_is_due() {
        assert!(Frames::default().due(Instant::now()));
    }

    #[test]
    fn a_frame_is_not_due_within_80_ms_of_the_last() {
        let start = Instant::now();
        let mut frames = Frames::default();

        assert!(frames.due(start));
        assert!(!frames.due(start + Duration::from_millis(79)));
    }

    #[test]
    fn a_frame_is_due_80_ms_after_the_last() {
        let start = Instant::now();
        let mut frames = Frames::default();

        assert!(frames.due(start));
        assert!(!frames.due(start + Duration::from_millis(40)));
        assert!(frames.due(start + Duration::from_millis(80)));
        assert!(!frames.due(start + Duration::from_millis(120)));
    }
}

#[derive(Clone, Copy)]
enum SelectionMode {
    Current,
    All,
    LastFailed,
}

fn selection_cli(cli: &Cli, mode: SelectionMode) -> Cli {
    let mut cli = cli.clone();

    match mode {
        SelectionMode::Current => {}
        SelectionMode::All => {
            cli.changed = None;
            cli.related.clear();
            cli.last_failed = false;
        }
        SelectionMode::LastFailed => {
            cli.changed = None;
            cli.related.clear();
            cli.last_failed = true;
        }
    }

    cli
}

fn next_key(keys: &Option<Receiver<raw::Key>>) -> Option<raw::Key> {
    keys.as_ref()?.try_recv().ok()
}

/// Watch mode keeps one terminal session while it runs, waits for a change,
/// and runs again. `q` quits, `r` reruns now, `a` runs the whole workspace and
/// `f` runs the last-failed selection. The view is redrawn while it waits.
pub fn watch(
    cli: &Cli,
    root: &Path,
    capabilities: Capabilities,
    kind: ViewKind,
    fullscreen: bool,
) -> Result<Report> {
    if fullscreen {
        install_panic_restore();
    }

    let mut session = Session::open(fullscreen)?;

    #[cfg(any(unix, windows))]
    let keys = Some(raw::spawn_input());
    #[cfg(not(any(unix, windows)))]
    let keys: Option<Receiver<raw::Key>> = None;

    let mut observed = snapshot(root)?;
    let mut last_report: Option<Report> = None;
    let mut mode = SelectionMode::Current;

    loop {
        let run_cli = selection_cli(cli, mode);
        mode = SelectionMode::Current;

        let worker_root = root.to_path_buf();
        let (sender, receiver) = mpsc::channel();
        let progress = Progress::new(sender);
        let worker = thread::spawn(move || crate::run_report(&run_cli, &worker_root, &progress));
        let mut view = ActiveView::new(kind);
        let mut frames = Frames::default();

        loop {
            match receiver.recv_timeout(Duration::from_millis(80)) {
                Ok(event) => view.apply(event),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }

            match next_key(&keys) {
                Some(raw::Key::Quit) => {
                    session.finish()?;

                    if let Some(report) = last_report {
                        return Ok(report);
                    }

                    std::process::exit(0);
                }
                Some(raw::Key::Interrupt) => {
                    session.finish()?;
                    std::process::exit(130);
                }
                _ => {}
            }

            if frames.due(Instant::now()) {
                session.draw(&view, capabilities.color)?;
            }
        }

        let report = worker
            .join()
            .map_err(|_| anyhow!("the watch worker panicked"))??;
        last_report = Some(report);

        view.apply(Event::Phase(Phase::Watching));
        session.draw(&view, capabilities.color)?;

        let mut last_snapshot = Instant::now();

        loop {
            match next_key(&keys) {
                Some(raw::Key::Quit) => {
                    session.finish()?;

                    if let Some(report) = last_report {
                        return Ok(report);
                    }

                    std::process::exit(0);
                }
                Some(raw::Key::Interrupt) => {
                    session.finish()?;
                    std::process::exit(130);
                }
                Some(raw::Key::All) => {
                    mode = SelectionMode::All;
                    break;
                }
                Some(raw::Key::LastFailed) => {
                    mode = SelectionMode::LastFailed;
                    break;
                }
                Some(raw::Key::Rerun) => break,
                _ => {}
            }

            thread::sleep(Duration::from_millis(80));
            session.draw(&view, capabilities.color)?;

            if last_snapshot.elapsed() >= Duration::from_millis(700) {
                last_snapshot = Instant::now();
                let next = snapshot(root)?;

                if next != observed {
                    observed = next;
                    break;
                }
            }
        }
    }
}
