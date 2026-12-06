use std::io::{self, IsTerminal, Write};

use anyhow::{Result, bail};

/// A real terminal. POSIX is the primary backend; Windows uses the console
/// API directly, with no crate in between.
pub struct SystemTerminal {
    out: io::Stdout,
    #[cfg(windows)]
    original_output_mode: Option<u32>,
}

impl SystemTerminal {
    pub fn open() -> Result<Self> {
        if !io::stdout().is_terminal() {
            bail!("the live view needs an interactive terminal");
        }

        #[cfg(windows)]
        let original_output_mode = windows::enable_virtual_terminal()?;

        Ok(Self {
            out: io::stdout(),
            #[cfg(windows)]
            original_output_mode,
        })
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

        #[cfg(windows)]
        if let Some(size) = windows::size() {
            return size;
        }

        (24, 80)
    }

    pub fn write(&mut self, text: &str) -> Result<()> {
        self.out.write_all(text.as_bytes())?;
        self.out.flush()?;
        Ok(())
    }

    /// Put the console back the way it was. Called before exit and on drop.
    pub fn restore(&mut self) {
        #[cfg(windows)]
        if let Some(mode) = self.original_output_mode.take() {
            let _ = windows::set_output_mode(mode);
        }
    }
}

impl Drop for SystemTerminal {
    fn drop(&mut self) {
        self.restore();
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

#[cfg(windows)]
mod windows {
    use std::ffi::c_void;

    use anyhow::{Result, bail};

    type Handle = *mut c_void;
    type Dword = u32;
    type Bool = i32;

    const STD_OUTPUT_HANDLE: Dword = -11_i32 as Dword;
    const ENABLE_VIRTUAL_TERMINAL_PROCESSING: Dword = 0x0004;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Coord {
        x: i16,
        y: i16,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct SmallRect {
        left: i16,
        top: i16,
        right: i16,
        bottom: i16,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct ConsoleScreenBufferInfo {
        size: Coord,
        cursor_position: Coord,
        attributes: u16,
        window: SmallRect,
        maximum_window_size: Coord,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetStdHandle(which: Dword) -> Handle;
        fn GetConsoleMode(handle: Handle, mode: *mut Dword) -> Bool;
        fn SetConsoleMode(handle: Handle, mode: Dword) -> Bool;
        fn GetConsoleScreenBufferInfo(handle: Handle, info: *mut ConsoleScreenBufferInfo) -> Bool;
    }

    fn output_handle() -> Result<Handle> {
        let handle = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) };

        if handle.is_null() || handle as isize == -1 {
            bail!("could not open the Windows console output");
        }

        Ok(handle)
    }

    pub fn enable_virtual_terminal() -> Result<Option<Dword>> {
        let handle = output_handle()?;
        let mut mode: Dword = 0;

        if unsafe { GetConsoleMode(handle, &mut mode) } == 0 {
            bail!("could not read the Windows console mode");
        }

        if mode & ENABLE_VIRTUAL_TERMINAL_PROCESSING == 0
            && unsafe { SetConsoleMode(handle, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) } == 0
        {
            bail!("this Windows console cannot render ANSI output");
        }

        Ok(Some(mode))
    }

    pub fn set_output_mode(mode: Dword) -> Result<()> {
        let handle = output_handle()?;

        if unsafe { SetConsoleMode(handle, mode) } == 0 {
            bail!("could not restore the Windows console mode");
        }

        Ok(())
    }

    pub fn size() -> Option<(usize, usize)> {
        let handle = output_handle().ok()?;
        let mut info = ConsoleScreenBufferInfo::default();

        if unsafe { GetConsoleScreenBufferInfo(handle, &mut info) } == 0 {
            return None;
        }

        let columns = info.window.right as i32 - info.window.left as i32 + 1;
        let rows = info.window.bottom as i32 - info.window.top as i32 + 1;

        (columns > 0 && rows > 0).then_some((rows as usize, columns as usize))
    }
}
