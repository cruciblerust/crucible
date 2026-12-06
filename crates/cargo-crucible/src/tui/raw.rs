#[cfg(unix)]
use std::io::Read;
#[cfg(unix)]
use std::sync::mpsc::{self, Receiver};
#[cfg(unix)]
use std::thread;

#[cfg_attr(not(unix), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Quit,
    Rerun,
    All,
    LastFailed,
    Interrupt,
    Unknown,
}

#[cfg(unix)]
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
#[cfg(unix)]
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

/// Other platforms keep canonical input for now; fullscreen is POSIX-only.
#[cfg(not(unix))]
pub struct RawMode;

#[cfg(not(unix))]
impl RawMode {
    pub fn enable() -> anyhow::Result<Self> {
        Ok(Self)
    }

    pub fn disable(&mut self) {}
}

#[cfg(all(test, unix))]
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
