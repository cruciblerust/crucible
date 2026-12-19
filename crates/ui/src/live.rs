//! A map on the terminal while a run goes: it opens on the terminal (the
//! alternate screen when full-screen), redraws as tests start and end, at
//! most every 80 ms, and once a second when nothing else happens, so the
//! clock moves through a long test, and closes before the report is written.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::capabilities::Capabilities;
use crate::map::Map;
use crate::presenter::{FullscreenPresenter, InlinePresenter};
use crate::terminal::SystemTerminal;

/// A fast suite ends tests faster than an eye reads.
const REDRAW: Duration = Duration::from_millis(80);

pub struct Live {
    map: Map,
    terminal: SystemTerminal,
    inline: InlinePresenter,
    fullscreen: FullscreenPresenter,
    color: bool,
    started: Instant,
    drawn: Instant,
    second: u64,
    page_at: usize,
}

impl Live {
    /// The map on this terminal, or none where a screen cannot be redrawn
    /// (a pipe, CI, `TERM=dumb`) or is narrower than the map.
    pub fn open(fullscreen: bool, brand: &str, expected: Option<usize>) -> Option<Self> {
        let capabilities = Capabilities::detect();
        if !capabilities.animation {
            return None;
        }
        let (lines, columns) = SystemTerminal::size();
        let map = Map::new(columns, lines, fullscreen, brand, expected)?;
        let mut terminal = SystemTerminal::open().ok()?;
        let presenter = FullscreenPresenter::new();
        if fullscreen {
            terminal.write(presenter.begin()).ok()?;
        }
        let now = Instant::now();
        let mut live = Self {
            map,
            terminal,
            inline: InlinePresenter::new(),
            fullscreen: presenter,
            color: capabilities.color,
            started: now,
            drawn: now,
            second: 0,
            page_at: 0,
        };
        live.draw();
        Some(live)
    }

    pub fn started(&mut self, id: &str) {
        self.map.started(id);
        self.redraw(false);
    }

    pub fn finished(&mut self, outcome: &str) {
        self.map.finished(outcome);
        self.redraw(false);
    }

    /// Called while nothing is said: redraws when the second has turned.
    pub fn tick(&mut self) {
        if now_seconds() != self.second {
            self.redraw(true);
        }
    }

    fn redraw(&mut self, force: bool) {
        // A page turn is never held back: the whole map changed.
        let page = self.map.page();
        let turned = page != self.page_at;
        if force || turned || self.drawn.elapsed() >= REDRAW {
            self.page_at = page;
            self.draw();
        }
    }

    fn draw(&mut self) {
        let now = now_seconds();
        self.second = now;
        self.drawn = Instant::now();
        let screen = self.map.draw(self.started.elapsed(), &wall_clock(now), now);
        let frame = if self.map.fullscreen() {
            self.fullscreen.present(&screen, self.color)
        } else {
            self.inline.present(&screen, self.color)
        };
        let _ = self.terminal.write(&frame);
    }

    /// The last frame, then the terminal handed back: the alternate screen
    /// left, or the cursor under the inline frame.
    pub fn close(mut self) {
        self.draw();
        let end = if self.map.fullscreen() {
            self.fullscreen.finish().to_owned()
        } else {
            self.inline.finish()
        };
        let _ = self.terminal.write(&end);
        self.terminal.restore();
    }
}

fn now_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// `14:07` in local time, its colon blinking a second on, a second off.
pub fn wall_clock(seconds: u64) -> String {
    let (hours, minutes) = local_hour_minute(seconds);
    let colon = if seconds.is_multiple_of(2) { ':' } else { ' ' };
    format!("{hours:02}{colon}{minutes:02}")
}

#[cfg(unix)]
fn local_hour_minute(seconds: u64) -> (u32, u32) {
    let time = libc::time_t::try_from(seconds).unwrap_or_default();
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: both pointers are to locals that outlive the call.
    let ok = unsafe { !libc::localtime_r(&time, &mut tm).is_null() };
    if ok {
        (
            u32::try_from(tm.tm_hour).unwrap_or(0),
            u32::try_from(tm.tm_min).unwrap_or(0),
        )
    } else {
        utc(seconds)
    }
}

#[cfg(not(unix))]
fn local_hour_minute(seconds: u64) -> (u32, u32) {
    utc(seconds)
}

fn utc(seconds: u64) -> (u32, u32) {
    let of_day = seconds % 86_400;
    (
        u32::try_from(of_day / 3600).unwrap_or(0),
        u32::try_from(of_day % 3600 / 60).unwrap_or(0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wall_clock_blinks_its_colon() {
        let even = wall_clock(1_000_000);
        let odd = wall_clock(1_000_001);
        assert_eq!(5, even.chars().count());
        assert_eq!(':', even.chars().nth(2).unwrap());
        assert_eq!(' ', odd.chars().nth(2).unwrap());
    }
}
