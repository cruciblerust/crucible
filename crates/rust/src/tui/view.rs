use std::time::Instant;

use crate::progress::{Event, Phase};
use crate::report::{Outcome, Step};

use super::screen::{Color, Screen, Style};

const SPINNER: [&str; 4] = ["◆", "✦", "◇", "✦"];

#[derive(Debug)]
pub struct State {
    phase: Phase,
    selection: Option<String>,
    executor: Option<String>,
    steps: Vec<Step>,
    started: Instant,
}

impl State {
    pub fn new() -> Self {
        Self {
            phase: Phase::Selecting,
            selection: None,
            executor: None,
            steps: Vec::new(),
            started: Instant::now(),
        }
    }

    pub fn apply(&mut self, event: Event) {
        match event {
            Event::Phase(phase) => self.phase = phase,
            Event::Selection(selection) => self.selection = Some(selection),
            Event::Executor(executor) => self.executor = Some(executor),
            Event::Step(step) => self.steps.push(step),
            Event::SuiteStarted { .. } | Event::TestFinished { .. } => {}
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewKind {
    Console,
    Map,
}

pub enum ActiveView {
    Console(ConsoleView),
    Map(MapView),
}

impl ActiveView {
    pub fn new(kind: ViewKind) -> Self {
        match kind {
            ViewKind::Console => Self::Console(ConsoleView::new()),
            ViewKind::Map => Self::Map(MapView::new()),
        }
    }

    pub fn apply(&mut self, event: Event) {
        match self {
            Self::Console(view) => view.apply(event),
            Self::Map(view) => view.apply(event),
        }
    }

    pub fn draw(&self, columns: usize, rows: usize, color: bool) -> Screen {
        match self {
            Self::Console(view) => view.draw(columns, rows, color),
            Self::Map(view) => view.draw(columns, rows, color),
        }
    }
}

pub struct ConsoleView {
    state: State,
}

impl ConsoleView {
    pub fn new() -> Self {
        Self {
            state: State::new(),
        }
    }

    pub fn apply(&mut self, event: Event) {
        self.state.apply(event);
    }

    pub fn draw(&self, columns: usize, rows: usize, color: bool) -> Screen {
        let height = rows.clamp(1, 10);
        let mut screen = Screen::new(columns, height);
        let width = screen.width();

        let header = match &self.state.selection {
            Some(selection) => format!("crucible  {selection}"),
            None => "crucible".to_string(),
        };
        screen.put(0, 0, &header, Style::bold());

        let elapsed = elapsed(self.state.started);
        let phase = format!(
            "{}  {}  {}",
            self.state.phase.label(),
            spinner(self.state.started),
            elapsed
        );
        screen.put(0, 1, &phase, Style::fg(Color::Cyan));

        if height >= 4 {
            let executor = self.state.executor.as_deref().unwrap_or("");
            screen.put(0, 2, executor, Style::default());

            let step_rows = height.saturating_sub(3);
            let start = self.state.steps.len().saturating_sub(step_rows);

            if self.state.steps.is_empty() {
                screen.put(0, 3, "waiting for the first step", Style::default());
            } else {
                for (row, step) in self.state.steps[start..].iter().enumerate() {
                    let y = 3 + row;
                    if y >= height {
                        break;
                    }
                    draw_step(&mut screen, y, width, step, color);
                }
            }
        }

        screen
    }
}

pub struct MapView {
    state: State,
    total: usize,
    cells: Vec<Outcome>,
    current: Option<String>,
}

impl MapView {
    pub fn new() -> Self {
        Self {
            state: State::new(),
            total: 0,
            cells: Vec::new(),
            current: None,
        }
    }

    pub fn apply(&mut self, event: Event) {
        match event {
            Event::SuiteStarted { total } => {
                self.total = self.cells.len().max(self.total) + total;
            }
            Event::TestFinished { name, outcome } => {
                self.cells.push(outcome);
                self.current = Some(name);
            }
            other => self.state.apply(other),
        }
    }

    pub fn draw(&self, columns: usize, rows: usize, color: bool) -> Screen {
        let height = rows.clamp(5, 18);
        let mut screen = Screen::new(columns, height);

        let header = match &self.state.selection {
            Some(selection) => format!("crucible  {selection}"),
            None => "crucible".to_string(),
        };
        screen.put(0, 0, &header, Style::bold());

        let total = self.total.max(self.cells.len()).max(1);
        let passed = self
            .cells
            .iter()
            .filter(|outcome| **outcome == Outcome::Passed)
            .count();
        let failed = self
            .cells
            .iter()
            .filter(|outcome| **outcome == Outcome::Failed)
            .count();
        let skipped = self
            .cells
            .iter()
            .filter(|outcome| **outcome == Outcome::Skipped)
            .count();

        let phase = format!(
            "{}  {}  {}  {} passed  {} failed  {} skipped",
            self.state.phase.label(),
            spinner(self.state.started),
            elapsed(self.state.started),
            passed,
            failed,
            skipped
        );
        screen.put(0, 1, &phase, Style::fg(Color::Cyan));

        let map_rows = height.saturating_sub(4);
        let capacity = map_rows * columns;
        let pages = total.div_ceil(capacity);
        let page = if total > capacity && !self.cells.is_empty() {
            ((self.cells.len() - 1) / capacity).min(pages - 1)
        } else {
            0
        };
        let start = page * capacity;

        for row in 0..map_rows {
            let y = 2 + row;

            for column in 0..columns {
                let index = start + row * columns + column;
                if index >= total {
                    break;
                }

                let (mark, style) = if index < self.cells.len() {
                    match self.cells[index] {
                        Outcome::Passed => ('#', Style::fg(Color::Green)),
                        Outcome::Failed => ('x', Style::fg(Color::Red)),
                        Outcome::Skipped => ('-', Style::fg(Color::Yellow)),
                        Outcome::Error | Outcome::Missing => ('!', Style::fg(Color::Magenta)),
                    }
                } else {
                    ('.', Style::fg(Color::DarkGray))
                };

                screen.put(
                    column,
                    y,
                    &mark.to_string(),
                    if color { style } else { Style::default() },
                );
            }
        }

        let end = (start + capacity).min(total);
        let current = self.current.as_deref().unwrap_or("waiting for a test");
        let prefix = if pages > 1 {
            format!("{}-{} of {total}  ", start + 1, end)
        } else {
            String::new()
        };
        screen.put(
            0,
            height - 2,
            &format!("{prefix}{current}"),
            Style::default(),
        );

        let done = self.cells.len().min(total);
        let percent = done * 100 / total;
        let bar_width = columns.saturating_sub(8);
        let filled = if bar_width > 0 {
            done * bar_width / total
        } else {
            0
        };
        let bar = format!(
            "[{}{}] {:>3}%",
            "#".repeat(filled),
            "-".repeat(bar_width - filled),
            percent
        );
        screen.put(0, height - 1, &bar, Style::fg(Color::Cyan));

        screen
    }
}

fn draw_step(screen: &mut Screen, y: usize, width: usize, step: &Step, color: bool) {
    let (label, style) = match step.outcome {
        Outcome::Passed => ("PASS", Style::fg(Color::Green)),
        Outcome::Failed => ("FAIL", Style::fg(Color::Red)),
        Outcome::Skipped => ("SKIP", Style::fg(Color::Yellow)),
        Outcome::Error => ("ERR ", Style::fg(Color::Magenta)),
        Outcome::Missing => ("MISS", Style::fg(Color::Magenta)),
    };

    screen.put(0, y, label, if color { style } else { Style::default() });
    screen.put(5, y, &step.name, Style::default());

    let mut used = 5 + step.name.chars().count();
    if let Some(detail) = &step.detail
        && used + 2 < width
    {
        screen.put(used + 2, y, detail, Style::fg(Color::DarkGray));
        used += 2 + detail.chars().count();
    }

    let duration = duration(step.duration_ms);
    let duration_width = duration.chars().count();
    if used + 1 + duration_width <= width {
        screen.put(
            width - duration_width,
            y,
            &duration,
            Style::fg(Color::DarkGray),
        );
    }
}

fn spinner(started: Instant) -> &'static str {
    let phase = (started.elapsed().as_millis() / 120) as usize % SPINNER.len();
    SPINNER[phase]
}

fn elapsed(started: Instant) -> String {
    let seconds = started.elapsed().as_secs_f64();

    if seconds < 60.0 {
        format!("{seconds:.1}s")
    } else {
        let total = seconds as u64;
        format!("{}m {:02}s", total / 60, total % 60)
    }
}

fn duration(milliseconds: u128) -> String {
    if milliseconds < 1_000 {
        format!("{milliseconds}ms")
    } else {
        format!("{:.1}s", milliseconds as f64 / 1_000.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(view: &ConsoleView) -> String {
        let screen = view.draw(80, 10, false);

        (0..screen.height())
            .map(|row| screen.render_row(row, false))
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn the_console_view_shows_the_selection_phase_and_step() {
        let mut view = ConsoleView::new();
        view.apply(Event::Selection("changed since HEAD".to_string()));
        view.apply(Event::Phase(Phase::Testing));
        view.apply(Event::Step(Step::passed("tests", Some(0), 1_200)));

        let frame = frame(&view);
        assert!(frame.contains("crucible  changed since HEAD"));
        assert!(frame.contains("testing"));
        assert!(frame.contains("PASS tests"));
        assert!(frame.contains("1.2s"));
    }

    #[test]
    fn the_console_view_is_bounded_by_the_terminal() {
        let view = ConsoleView::new();
        let screen = view.draw(20, 2, false);

        assert_eq!(2, screen.height());
        assert_eq!(20, screen.width());
    }

    #[test]
    fn the_map_view_shows_cells_and_counts() {
        let mut view = MapView::new();
        view.apply(Event::SuiteStarted { total: 4 });
        view.apply(Event::TestFinished {
            name: "a".to_string(),
            outcome: Outcome::Passed,
        });
        view.apply(Event::TestFinished {
            name: "b".to_string(),
            outcome: Outcome::Failed,
        });

        let screen = view.draw(80, 10, false);
        let frame = (0..screen.height())
            .map(|row| screen.render_row(row, false))
            .collect::<Vec<_>>()
            .join("\n");

        assert!(frame.contains("#x.."));
        assert!(frame.contains("1 passed"));
        assert!(frame.contains("1 failed"));
        assert!(frame.contains("50%"));
    }
}
