//! The run as a map: one cell per test, filling as the run goes, under a
//! title strip and over a band of readouts and one progress bar. Crucible
//! PHP's map view (`src/Reporting/MapView.php`), drawn here for every side
//! that writes the event stream.
//!
//! Three things make it readable, as in the disk utilities it is modelled on:
//!
//! - **Its size does not move.** The frame's height is fixed at its first
//!   draw: a frame that grew would push every readout under it down.
//! - **A cell is one test.** A run larger than the map is shown a page at a
//!   time (`tests 1–780 of 1450`), never averaged.
//! - **Elapsed and remaining are always on screen**, beside the bar.
//!
//! The total comes from the run's history: the tests the files to run held
//! last time. A file with no history adds its tests as they come, so the
//! total grows, and the estimate says nothing until the first test ends.

use std::collections::BTreeMap;
use std::time::Duration;

use crate::screen::{Color, Line, Screen, Style, truncate};

/// Map rows an inline frame may take, so it stays a panel and not a takeover.
const INLINE_ROWS: usize = 10;
/// Rows that are not map: the cap and title, the map box's rules and the
/// running test, the band's five rows, the bar and the last border.
const CHROME: usize = 13;
const BOX_ROWS: usize = 5;
/// Columns the map's border and padding take from each side.
const GUTTER: usize = 2;
const LEGEND_WIDTH: usize = 32;
const MIN_BOX: usize = 14;
/// Below this there is no honest way to fit the band: the plain report only.
pub const MIN_WIDTH: usize = 40;
const LABEL_WIDTH: usize = 9;
/// The share of a full screen the map may take before it pages.
const SCREEN_SHARE: f64 = 0.66;
const MIN_ROWS: usize = 4;
/// The mark's cycle: the diamond opening and closing, a phase a second.
const MARK: [&str; 4] = ["◆", "✦", "◇", "✦"];

/// The map's state: what the run said, and the geometry fixed at its start.
#[derive(Debug, Clone)]
pub struct Map {
    fullscreen: bool,
    brand: String,
    width: usize,
    columns: usize,
    rows: usize,
    /// The tests the history expects, or none.
    expected: Option<usize>,
    /// Each finished test's outcome, by its place in the run.
    cells: Vec<String>,
    tally: BTreeMap<String, usize>,
    current: String,
}

impl Map {
    /// A map for a terminal of `width` columns and `lines` rows: `brand`
    /// is the title strip's text, `expected` the tests the run should hold.
    /// None when the terminal is narrower than [`MIN_WIDTH`].
    pub fn new(
        width: usize,
        lines: usize,
        fullscreen: bool,
        brand: &str,
        expected: Option<usize>,
    ) -> Option<Self> {
        if width < MIN_WIDTH {
            return None;
        }
        let columns = width.saturating_sub(2 * GUTTER).max(1);
        let budget = if fullscreen {
            let usable = lines.saturating_sub(CHROME).max(1);
            ((usable as f64 * SCREEN_SHARE) as usize)
                .max(MIN_ROWS)
                .min(usable)
                .max(1)
        } else {
            INLINE_ROWS
        };
        // Only as tall as the population needs, when it is known.
        let rows = match expected {
            Some(total) if total > 0 => total.div_ceil(columns).clamp(1, budget),
            _ => budget.min(MIN_ROWS),
        };
        Some(Self {
            fullscreen,
            brand: brand.to_owned(),
            width,
            columns,
            rows,
            expected,
            cells: Vec::new(),
            tally: BTreeMap::new(),
            current: String::new(),
        })
    }

    pub fn fullscreen(&self) -> bool {
        self.fullscreen
    }

    /// The frame's height, the same on every draw.
    pub fn height(&self) -> usize {
        self.rows + CHROME
    }

    /// Learns the run's size after the frame opened (a Cargo run learns it a
    /// test binary at a time): the total and estimate follow it, the frame's
    /// height does not.
    pub fn expect(&mut self, total: usize) {
        self.expected = Some(total);
    }

    pub fn started(&mut self, id: &str) {
        id.clone_into(&mut self.current);
    }

    pub fn finished(&mut self, outcome: &str) {
        *self.tally.entry(outcome.to_owned()).or_default() += 1;
        self.cells.push(outcome.to_owned());
    }

    pub fn done(&self) -> usize {
        self.cells.len()
    }

    /// The run's size as known now: the history's, or what has run if more.
    pub fn total(&self) -> usize {
        self.expected.unwrap_or(0).max(self.done())
    }

    fn window(&self) -> usize {
        self.rows * self.columns
    }

    /// The window on screen: the one the last finished test is in.
    pub fn page(&self) -> usize {
        self.done().saturating_sub(1) / self.window()
    }

    fn first(&self) -> usize {
        self.page() * self.window()
    }

    fn failures(&self) -> usize {
        self.tally.get("fail").copied().unwrap_or(0) + self.tally.get("error").copied().unwrap_or(0)
    }

    /// The frame at `elapsed` since the run began; `clock` the wall clock
    /// shown top right (`14:07`, its colon blinking), `second` the second
    /// it is drawn in, which turns the mark.
    pub fn draw(&self, elapsed: Duration, clock: &str, second: u64) -> Screen {
        let width = self.width;
        let inner = width.saturating_sub(10).max(3);
        let legend = legend_width(inner).min(inner.saturating_sub(2).max(1));
        let time = ((inner - legend) / 2).max(1);
        let tests = inner.saturating_sub(legend + time).max(1);

        let mut screen = Screen::new(width, self.height());
        let mut y = 0;
        let mut put = |line: Line, screen: &mut Screen| {
            line.draw(screen, y);
            y += 1;
        };
        put(rule('┌', '─', '┐', width), &mut screen);
        put(self.title(width, clock, second), &mut screen);
        put(titled_rule("Suite", width, '├', '┤'), &mut screen);
        for row in 0..self.rows {
            put(self.map_row(row, width), &mut screen);
        }
        put(rule('├', '─', '┤', width), &mut screen);
        put(self.current_row(width), &mut screen);
        put(rule('└', '─', '┘', width), &mut screen);
        for row in 0..BOX_ROWS {
            put(
                self.band_row(row, time, tests, legend, elapsed),
                &mut screen,
            );
        }
        put(self.bar_row(width), &mut screen);
        put(rule('└', '─', '┘', width), &mut screen);
        screen
    }

    fn title(&self, width: usize, clock: &str, second: u64) -> Line {
        let inner = width.saturating_sub(4).max(1);
        let mark = MARK[(second % MARK.len() as u64) as usize];
        let mark_color = if second.is_multiple_of(2) {
            Color::Ember
        } else {
            Color::Flame
        };
        let room = inner.saturating_sub(1 + clock.chars().count());
        let brand = truncate(&self.brand, room);
        let lead = (inner.saturating_sub(brand.chars().count()) / 2).saturating_sub(1);
        boxed(width, |line| {
            line.add(mark, Style::fg(mark_color))
                .pad(lead)
                .add(&brand, Style::bold())
                .pad(room.saturating_sub(lead + brand.chars().count()))
                .add(clock, Style::dim());
        })
    }

    fn map_row(&self, row: usize, width: usize) -> Line {
        let start = self.first() + row * self.columns;
        let total = self.total();
        boxed(width, |line| {
            for column in 0..self.columns {
                let index = start + column;
                match self.cells.get(index) {
                    Some(outcome) => {
                        let (glyph, color) = glyph(outcome);
                        line.add(glyph, Style::fg(color));
                    }
                    None if index < total || self.expected.is_none() => {
                        line.add("░", Style::dim());
                    }
                    None => {
                        line.pad(1);
                    }
                }
            }
        })
    }

    fn current_row(&self, width: usize) -> Line {
        boxed(width, |line| {
            if !self.current.is_empty() {
                line.add("▸ ", Style::fg(Color::Ember)).add(
                    &truncate(&self.current, width.saturating_sub(6).max(1)),
                    Style::dim(),
                );
            }
        })
    }

    fn band_row(
        &self,
        row: usize,
        time: usize,
        tests: usize,
        legend: usize,
        elapsed: Duration,
    ) -> Line {
        let cells = [time, tests, legend];
        if row == 0 {
            let mut line = Line::new();
            for (i, (title, cell)) in ["Time", "Tests", "Legend"].iter().zip(cells).enumerate() {
                let label = format!(" {title} ");
                line.add(if i == 0 { "┌─" } else { "┬─" }, Style::fg(Color::Ember))
                    .add(&label, Style::bold())
                    .add(
                        &"─".repeat((cell + 1).saturating_sub(label.chars().count())),
                        Style::fg(Color::Ember),
                    );
            }
            line.add("┐", Style::fg(Color::Ember));
            return line;
        }
        if row == BOX_ROWS - 1 {
            let mut line = Line::new();
            for (i, cell) in cells.iter().enumerate() {
                line.add(
                    &format!("{}{}", if i == 0 { '├' } else { '┴' }, "─".repeat(cell + 2)),
                    Style::fg(Color::Ember),
                );
            }
            line.add("┤", Style::fg(Color::Ember));
            return line;
        }
        let done = self.done();
        let total = self.total();
        let seconds = elapsed.as_secs_f64();
        let remaining = if done == 0 || self.expected.is_none() {
            None
        } else {
            Some(seconds / done as f64 * total.saturating_sub(done) as f64)
        };
        let shown = |value: Option<f64>| value.map_or_else(|| "--:--".to_owned(), clock_of);
        let (time_label, time_value) = match row {
            1 => ("Estimated", shown(remaining.map(|r| seconds + r))),
            2 => ("Elapsed", clock_of(seconds)),
            _ => ("Remaining", shown(remaining)),
        };
        let (tests_label, tests_value) = match row {
            1 => ("Current", done.to_string()),
            2 => (
                "Total",
                if self.expected.is_some() {
                    total.to_string()
                } else {
                    format!("{total}+")
                },
            ),
            _ => ("Failed", self.failures().to_string()),
        };
        let mut line = Line::new();
        band_cell(&mut line, time, |into| {
            readout(into, time_label, &time_value, time)
        });
        band_cell(&mut line, tests, |into| {
            readout(into, tests_label, &tests_value, tests)
        });
        band_cell(&mut line, legend, |into| legend_cells(into, row, legend));
        line.add("│", Style::fg(Color::Ember));
        line
    }

    fn bar_row(&self, width: usize) -> Line {
        let inner = width.saturating_sub(4).max(1);
        let total = self.total();
        let done = self.done();
        let ratio = if total == 0 {
            0.0
        } else {
            (done as f64 / total as f64).min(1.0)
        };
        let percent = format!("{:3}%", (ratio * 100.0).round() as u32);
        let window = if total == 0 {
            String::new()
        } else if self.window() >= total {
            format!("{total} tests")
        } else {
            let last = (self.first() + self.window()).min(total);
            format!("tests {}–{last} of {total}", self.first() + 1)
        };
        let bar = inner
            .saturating_sub(window.chars().count() + percent.chars().count() + 3)
            .max(4);
        let filled = (ratio * bar as f64).round() as usize;
        boxed(width, |line| {
            line.add(&window, Style::dim())
                .pad(2)
                .add(&"█".repeat(filled), Style::fg(Color::Ember))
                .add(&"░".repeat(bar - filled), Style::dim())
                .add(&format!(" {percent}"), Style::bold());
        })
    }
}

/// The glyph and colour of an outcome, in the rules' words.
pub fn glyph(outcome: &str) -> (&'static str, Color) {
    match outcome {
        "pass" => ("█", Color::Green),
        "cached" => ("↻", Color::Green),
        "fail" => ("✕", Color::Red),
        "error" => ("✕", Color::Ember),
        "risky" => ("!", Color::Yellow),
        "incomplete" => ("?", Color::Cyan),
        "skip" => ("·", Color::DarkGray),
        _ => ("?", Color::Magenta),
    }
}

fn legend_width(inner: usize) -> usize {
    ((inner as f64 * 0.40) as usize).clamp(MIN_BOX, LEGEND_WIDTH.max(MIN_BOX))
}

fn rule(left: char, fill: char, right: char, width: usize) -> Line {
    let mut line = Line::new();
    line.add(
        &format!(
            "{left}{}{right}",
            fill.to_string().repeat(width.saturating_sub(2))
        ),
        Style::fg(Color::Ember),
    );
    line
}

fn titled_rule(title: &str, width: usize, left: char, right: char) -> Line {
    let label = format!(" {title} ");
    let mut line = Line::new();
    line.add(&format!("{left}─"), Style::fg(Color::Ember))
        .add(&label, Style::bold())
        .add(
            &format!(
                "{}{right}",
                "─".repeat(width.saturating_sub(label.chars().count() + 3))
            ),
            Style::fg(Color::Ember),
        );
    line
}

/// A row with the box's side borders around what `content` adds, padded
/// to the box from what it wrote.
fn boxed(width: usize, content: impl FnOnce(&mut Line)) -> Line {
    let inner = width.saturating_sub(4).max(1);
    let mut line = Line::new();
    line.add("│ ", Style::fg(Color::Ember));
    let before = line.width();
    content(&mut line);
    let used = line.width() - before;
    line.pad(inner.saturating_sub(used))
        .add(" │", Style::fg(Color::Ember));
    line
}

fn band_cell(line: &mut Line, cell: usize, content: impl FnOnce(&mut Line)) {
    line.add("│ ", Style::fg(Color::Ember));
    let before = line.width();
    content(line);
    let used = line.width() - before;
    line.pad(cell.saturating_sub(used) + 1);
}

/// A label and its value, the colons and the values lined up.
fn readout(line: &mut Line, label: &str, value: &str, cell: usize) {
    let room = cell.saturating_sub(LABEL_WIDTH + 2).max(1);
    line.add(&format!("{label:>LABEL_WIDTH$}: "), Style::dim())
        .add(&format!("{value:>room$}"), Style::bold());
}

fn legend_cells(line: &mut Line, row: usize, cell: usize) {
    let entries: [(Option<&str>, &str); 2] = match row {
        1 => [(Some("pass"), "passed"), (Some("fail"), "failed")],
        2 => [(Some("risky"), "risky"), (Some("incomplete"), "incomplete")],
        _ => [(Some("skip"), "skipped"), (None, "pending")],
    };
    let each = ((cell.max(1) - 1) / 2).max(3);
    for (i, (outcome, label)) in entries.iter().enumerate() {
        if i > 0 {
            line.pad(1);
        }
        match outcome {
            Some(outcome) => {
                let (glyph, color) = glyph(outcome);
                line.add(glyph, Style::fg(color));
            }
            None => {
                line.add("░", Style::dim());
            }
        }
        let text = truncate(label, each - 2);
        line.add(&format!(" {text:<width$}", width = each - 2), Style::dim());
    }
}

/// Seconds as `mm:ss`, or `h:mm:ss` once a run has earned the hour.
pub fn clock_of(seconds: f64) -> String {
    let whole = seconds.max(0.0).round() as u64;
    let (hours, minutes) = (whole / 3600, whole % 3600 / 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{:02}", whole % 60)
    } else {
        format!("{minutes:02}:{:02}", whole % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(map: &Map) -> Vec<String> {
        let screen = map.draw(Duration::from_secs(3), "14:07", 0);
        (0..screen.height())
            .map(|y| screen.render_row(y, false))
            .collect()
    }

    #[test]
    fn a_terminal_too_narrow_gets_no_map() {
        assert!(Map::new(39, 30, false, "crucible", Some(5)).is_none());
        assert!(Map::new(40, 30, false, "crucible", Some(5)).is_some());
    }

    #[test]
    fn every_row_is_the_terminal_wide_and_the_frame_does_not_grow() {
        let mut map = Map::new(60, 30, false, "crucible", None).unwrap();
        let height = map.height();
        for i in 0..500 {
            map.started(&format!("t{i}"));
            map.finished(if i % 7 == 0 { "fail" } else { "pass" });
            assert_eq!(height, map.height());
        }
        for row in text(&map) {
            assert_eq!(60, row.chars().count(), "{row:?}");
        }
    }

    #[test]
    fn the_cells_show_each_outcome_and_the_pending_ones() {
        let mut map = Map::new(60, 30, false, "crucible", Some(6)).unwrap();
        for outcome in ["pass", "fail", "error", "skip", "risky"] {
            map.finished(outcome);
        }
        map.started("tests/a.test.ts::adds");
        let rows = text(&map);
        assert!(rows[3].starts_with("│ █✕✕·!░ "), "{:?}", rows[3]);
        assert!(rows.iter().any(|r| r.contains("▸ tests/a.test.ts::adds")));
        assert!(
            rows.iter()
                .any(|r| r.contains("Current:") && r.contains(" 5 "))
        );
        assert!(
            rows.iter()
                .any(|r| r.contains("Failed:") && r.contains(" 2 "))
        );
        assert!(
            rows.iter()
                .any(|r| r.contains("6 tests") && r.contains(" 83%"))
        );
    }

    #[test]
    fn a_run_larger_than_the_map_is_shown_a_page_at_a_time() {
        let mut map = Map::new(44, 30, false, "crucible", Some(1000)).unwrap();
        for _ in 0..450 {
            map.finished("pass");
        }
        let rows = text(&map);
        assert!(
            rows.iter().any(|r| r.contains("tests 401–800 of 1000")),
            "{rows:#?}"
        );
    }

    #[test]
    fn an_unknown_total_says_so_and_estimates_nothing() {
        let mut map = Map::new(60, 30, false, "crucible", None).unwrap();
        map.finished("pass");
        let rows = text(&map);
        assert!(
            rows.iter()
                .any(|r| r.contains("Total:") && r.contains("1+"))
        );
        assert!(
            rows.iter()
                .any(|r| r.contains("Remaining:") && r.contains("--:--"))
        );
    }

    #[test]
    fn the_clock_is_minutes_and_seconds_then_hours() {
        assert_eq!("00:03", clock_of(3.2));
        assert_eq!("01:05", clock_of(65.0));
        assert_eq!("1:00:01", clock_of(3601.0));
    }
}
