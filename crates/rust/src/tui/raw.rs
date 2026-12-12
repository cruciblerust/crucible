use std::io::Read;
use std::sync::mpsc::{self, Receiver};
use std::thread;

#[cfg_attr(not(any(unix, windows)), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Quit,
    Rerun,
    All,
    LastFailed,
    Interrupt,
    Unknown,
}

fn key_for(byte: u8) -> Key {
    match byte {
        3 => Key::Interrupt,
        b'q' => Key::Quit,
        b'r' => Key::Rerun,
        b'a' => Key::All,
        b'f' => Key::LastFailed,
        _ => Key::Unknown,
    }
}

/// Read single bytes from a raw stdin on its own thread. The receiver closes
/// when stdin does; a blocked read is left behind only when the process exits.
pub fn spawn_input() -> Receiver<Key> {
    let (sender, receiver) = mpsc::channel();

    thread::spawn(move || {
        let mut input = std::io::stdin();
        let mut byte = [0_u8; 1];

        loop {
            match input.read(&mut byte) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if sender.send(key_for(byte[0])).is_err() {
                        break;
                    }
                }
            }
        }
    });

    receiver
}

/// POSIX termios raw mode. The original state is restored on `disable` or on
/// drop; Ctrl-C is a byte (`0x03`), not a signal.
#[cfg(unix)]
pub struct RawMode {
    original: libc::termios,
}

#[cfg(unix)]
impl RawMode {
    pub fn enable() -> anyhow::Result<Self> {
        let mut original: libc::termios = unsafe { std::mem::zeroed() };

        if unsafe { libc::tcgetattr(libc::STDIN_FILENO, &mut original) } != 0 {
            return Err(std::io::Error::last_os_error().into());
        }

        let mut raw = original;
        raw.c_lflag &= !(libc::ICANON | libc::ECHO | libc::ISIG | libc::IEXTEN);
        raw.c_iflag &= !(libc::IXON | libc::ICRNL | libc::BRKINT | libc::INPCK | libc::ISTRIP);
        raw.c_oflag &= !libc::OPOST;
        raw.c_cflag |= libc::CS8;
        raw.c_cc[libc::VMIN] = 1;
        raw.c_cc[libc::VTIME] = 0;

        if unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSAFLUSH, &raw) } != 0 {
            return Err(std::io::Error::last_os_error().into());
        }

        Ok(Self { original })
    }

    pub fn disable(&mut self) {
        unsafe {
            libc::tcsetattr(libc::STDIN_FILENO, libc::TCSAFLUSH, &self.original);
        }
    }
}

#[cfg(unix)]
impl Drop for RawMode {
    fn drop(&mut self) {
        self.disable();
    }
}

/// Windows console raw mode. Virtual-terminal input turns keys into bytes and
/// disables the console's own Ctrl-C processing.
#[cfg(windows)]
pub struct RawMode {
    original: u32,
}

#[cfg(windows)]
impl RawMode {
    pub fn enable() -> anyhow::Result<Self> {
        Ok(Self {
            original: windows::enable_raw()?,
        })
    }

    pub fn disable(&mut self) {
        let _ = windows::restore(self.original);
    }
}

#[cfg(windows)]
impl Drop for RawMode {
    fn drop(&mut self) {
        self.disable();
    }
}

/// Other platforms keep canonical input for now.
#[cfg(not(any(unix, windows)))]
pub struct RawMode;

#[cfg(not(any(unix, windows)))]
impl RawMode {
    pub fn enable() -> anyhow::Result<Self> {
        Ok(Self)
    }

    pub fn disable(&mut self) {}
}

#[cfg(windows)]
mod windows {
    use std::ffi::c_void;

    use anyhow::{Result, bail};

    type Handle = *mut c_void;
    type Dword = u32;
    type Bool = i32;

    const STD_INPUT_HANDLE: Dword = -10_i32 as Dword;
    const ENABLE_PROCESSED_INPUT: Dword = 0x0001;
    const ENABLE_LINE_INPUT: Dword = 0x0002;
    const ENABLE_ECHO_INPUT: Dword = 0x0004;
    const ENABLE_VIRTUAL_TERMINAL_INPUT: Dword = 0x0200;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetStdHandle(which: Dword) -> Handle;
        fn GetConsoleMode(handle: Handle, mode: *mut Dword) -> Bool;
        fn SetConsoleMode(handle: Handle, mode: Dword) -> Bool;
    }

    fn input_handle() -> Result<Handle> {
        let handle = unsafe { GetStdHandle(STD_INPUT_HANDLE) };

        if handle.is_null() || handle as isize == -1 {
            bail!("could not open the Windows console input");
        }

        Ok(handle)
    }

    pub fn enable_raw() -> Result<Dword> {
        let handle = input_handle()?;
        let mut original: Dword = 0;

        if unsafe { GetConsoleMode(handle, &mut original) } == 0 {
            bail!("could not read the Windows console mode");
        }

        let raw = (original & !(ENABLE_PROCESSED_INPUT | ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT))
            | ENABLE_VIRTUAL_TERMINAL_INPUT;

        if unsafe { SetConsoleMode(handle, raw) } == 0 {
            bail!("this Windows console cannot enter raw input mode");
        }

        Ok(original)
    }

    pub fn restore(mode: Dword) -> Result<()> {
        let handle = input_handle()?;

        if unsafe { SetConsoleMode(handle, mode) } == 0 {
            bail!("could not restore the Windows console mode");
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_recognised() {
        assert_eq!(Key::Interrupt, key_for(3));
        assert_eq!(Key::Quit, key_for(b'q'));
        assert_eq!(Key::Rerun, key_for(b'r'));
        assert_eq!(Key::All, key_for(b'a'));
        assert_eq!(Key::LastFailed, key_for(b'f'));
        assert_eq!(Key::Unknown, key_for(b'x'));
    }
}
