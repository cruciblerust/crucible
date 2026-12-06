mod capabilities;
mod presenter;
mod screen;
mod terminal;
mod view;

use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use anyhow::{Result, anyhow};

pub use capabilities::Capabilities;

use crate::progress::Progress;
use crate::report::Report;

use presenter::InlinePresenter;
use terminal::SystemTerminal;
use view::ConsoleView;

/// Run `work` on a worker thread while the inline console view redraws the
/// current phase and the steps already completed. The returned report is the
/// real one; the view only observed it.
pub fn run<F>(capabilities: Capabilities, work: F) -> Result<Report>
where
    F: FnOnce(Progress) -> Result<Report> + Send + 'static,
{
    let (sender, receiver) = mpsc::channel();
    let progress = Progress::new(sender);
    let worker = thread::spawn(move || work(progress));

    let mut terminal = SystemTerminal::open()?;
    let mut presenter = InlinePresenter::new();
    let mut view = ConsoleView::new();

    draw(&mut terminal, &mut presenter, &view, capabilities.color)?;

    loop {
        match receiver.recv_timeout(Duration::from_millis(80)) {
            Ok(event) => view.apply(event),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }

        draw(&mut terminal, &mut presenter, &view, capabilities.color)?;
    }

    terminal.write(&presenter.finish())?;

    worker
        .join()
        .map_err(|_| anyhow!("the live view worker panicked"))?
}

fn draw(
    terminal: &mut SystemTerminal,
    presenter: &mut InlinePresenter,
    view: &ConsoleView,
    color: bool,
) -> Result<()> {
    let (rows, columns) = SystemTerminal::size();
    let screen = view.draw(columns, rows, color);
    terminal.write(&presenter.present(&screen, color))
}
