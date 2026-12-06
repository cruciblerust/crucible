use std::io::{self, IsTerminal, Write};

use anyhow::{Result, bail};

/// A real terminal. POSIX is the primary backend; other platforms fall back
/// to the environment's columns/lines and plain ANSI writes.
pub struct SystemTerminal {
    out: io::Stdout,
}

impl SystemTerminal {
    pub fn open() -> Result<Self> {
        if !io::stdout().is_terminal() {
            bail!("the live view needs an interactive terminal");
        }

        Ok(Self { out: io::stdout() })
    }

    /// Rows and columns. `COLUMNS`/`LINES` win when set, then the OS query.
    pub fn size() -> (usize, usize) {
        if let Some(size) = env_size() {
            return size;
        }

        #[cfg(unix)]
        if let Some(size) = unix_size() {
            return size;
        }

        (24, 80)
    }

    pub fn write(&mut self, text: &str) -> Result<()> {
        self.out.write_all(text.as_bytes())?;
        self.out.flush()?;
        Ok(())
    }
}

fn env_size() -> Option<(usize, usize)> {
    let lines = std::env::var("LINES").ok()?.parse::<usize>().ok()?;
    let columns = std::env::var("COLUMNS").ok()?.parse::<usize>().ok()?;

    (lines > 0 && columns > 0).then_some((lines, columns))
}

#[cfg(unix)]
fn unix_size() -> Option<(usize, usize)> {
    let mut size: libc::winsize = unsafe { std::mem::zeroed() };
    let result = unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut size) };

    if result == 0 && size.ws_row > 0 && size.ws_col > 0 {
        Some((size.ws_row as usize, size.ws_col as usize))
    } else {
        None
    }
}
