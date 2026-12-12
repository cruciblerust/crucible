//! A wait woken by a change to a path, for a test's `eventually(changes:)`.
//!
//! The kernel says when a watched file or folder changes, so the wait sleeps
//! until then and no longer: kqueue on macOS, inotify on Linux. A path is
//! watched with its folder: a file written in place changes the file, and one
//! renamed into place, as a record is written whole, changes the folder. After
//! each change both are watched again, so a file replaced by a rename is the
//! one watched next. Elsewhere there is no watch, and the runner waits on its
//! own clock.

use std::io;
use std::path::Path;
use std::time::Duration;

/// A path being watched.
pub struct Watch {
    #[cfg(target_os = "macos")]
    inner: macos::Watch,
    #[cfg(target_os = "linux")]
    inner: linux::Watch,
}

impl Watch {
    /// Watches `path`, a file or folder; the path or its folder must exist.
    pub fn new(path: &Path) -> io::Result<Self> {
        #[cfg(target_os = "macos")]
        {
            Ok(Self {
                inner: macos::Watch::new(path.to_path_buf())?,
            })
        }
        #[cfg(target_os = "linux")]
        {
            Ok(Self {
                inner: linux::Watch::new(path.to_path_buf())?,
            })
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        {
            let _ = path;
            Err(io::Error::other(
                "crucible watches a path only on macOS and Linux",
            ))
        }
    }

    /// Sleeps until the path changes, or `timeout` passes. Returns whether it
    /// changed. A change made since the last wait, or since the watch began,
    /// wakes it at once.
    pub fn wait(&mut self, timeout: Duration) -> io::Result<bool> {
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        {
            self.inner.wait(timeout)
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        {
            let _ = timeout;
            Ok(false)
        }
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::c_void;
    use std::fs::{File, OpenOptions};
    use std::io;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
    use std::os::unix::fs::OpenOptionsExt;
    use std::path::PathBuf;
    use std::ptr;
    use std::time::Duration;

    /// `struct kevent` from `<sys/event.h>`.
    #[repr(C)]
    struct Kevent {
        ident: usize,
        filter: i16,
        flags: u16,
        fflags: u32,
        data: isize,
        udata: *mut c_void,
    }

    /// `struct timespec`.
    #[repr(C)]
    struct Timespec {
        tv_sec: i64,
        tv_nsec: i64,
    }

    unsafe extern "C" {
        fn kqueue() -> i32;
        fn kevent(
            kq: i32,
            changes: *const Kevent,
            nchanges: i32,
            events: *mut Kevent,
            nevents: i32,
            timeout: *const Timespec,
        ) -> i32;
    }

    const EVFILT_VNODE: i16 = -4;
    const EV_ADD: u16 = 0x0001;
    const EV_CLEAR: u16 = 0x0020;
    const NOTE_DELETE: u32 = 0x0001;
    const NOTE_WRITE: u32 = 0x0002;
    const NOTE_EXTEND: u32 = 0x0004;
    const NOTE_ATTRIB: u32 = 0x0008;
    const NOTE_RENAME: u32 = 0x0020;
    /// Opens a file only to be told of its changes.
    const O_EVTONLY: i32 = 0x8000;

    pub struct Watch {
        queue: OwnedFd,
        path: PathBuf,
        /// The path and its folder, open while they are watched; closing one
        /// ends its watch.
        open: Vec<File>,
    }

    impl Watch {
        pub fn new(path: PathBuf) -> io::Result<Self> {
            // SAFETY: kqueue takes no arguments and returns a new descriptor or -1.
            let fd = unsafe { kqueue() };
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: fd is a descriptor kqueue just opened, owned by nothing else.
            let queue = unsafe { OwnedFd::from_raw_fd(fd) };
            let mut watch = Self {
                queue,
                path,
                open: Vec::new(),
            };
            watch.arm()?;
            Ok(watch)
        }

        /// Opens the path and its folder again and watches both.
        fn arm(&mut self) -> io::Result<()> {
            self.open.clear();
            let folder = self.path.parent().map(PathBuf::from);
            for path in [Some(self.path.clone()), folder].into_iter().flatten() {
                if let Ok(file) = OpenOptions::new()
                    .read(true)
                    .custom_flags(O_EVTONLY)
                    .open(&path)
                {
                    self.add(file.as_raw_fd())?;
                    self.open.push(file);
                }
            }
            if self.open.is_empty() {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("neither {} nor its folder is there", self.path.display()),
                ));
            }
            Ok(())
        }

        fn add(&self, fd: RawFd) -> io::Result<()> {
            let change = Kevent {
                ident: fd as usize,
                filter: EVFILT_VNODE,
                flags: EV_ADD | EV_CLEAR,
                fflags: NOTE_DELETE | NOTE_WRITE | NOTE_EXTEND | NOTE_ATTRIB | NOTE_RENAME,
                data: 0,
                udata: ptr::null_mut(),
            };
            // SAFETY: one valid change, no events asked for, no timeout.
            let done = unsafe {
                kevent(
                    self.queue.as_raw_fd(),
                    &change,
                    1,
                    ptr::null_mut(),
                    0,
                    ptr::null(),
                )
            };
            if done < 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            }
        }

        pub fn wait(&mut self, timeout: Duration) -> io::Result<bool> {
            let timeout = Timespec {
                tv_sec: timeout.as_secs() as i64,
                tv_nsec: i64::from(timeout.subsec_nanos()),
            };
            let mut event = Kevent {
                ident: 0,
                filter: 0,
                flags: 0,
                fflags: 0,
                data: 0,
                udata: ptr::null_mut(),
            };
            // SAFETY: room for one event, a valid timeout, no changes.
            let got = unsafe {
                kevent(
                    self.queue.as_raw_fd(),
                    ptr::null(),
                    0,
                    &mut event,
                    1,
                    &timeout,
                )
            };
            if got < 0 {
                return Err(io::Error::last_os_error());
            }
            if got > 0 {
                self.arm()?;
            }
            Ok(got > 0)
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::ffi::{CString, c_char, c_int, c_void};
    use std::io;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    use std::path::PathBuf;
    use std::time::Duration;

    /// `struct pollfd` from `<poll.h>`.
    #[repr(C)]
    struct PollFd {
        fd: c_int,
        events: i16,
        revents: i16,
    }

    unsafe extern "C" {
        fn inotify_init1(flags: c_int) -> c_int;
        fn inotify_add_watch(fd: c_int, path: *const c_char, mask: u32) -> c_int;
        fn poll(fds: *mut PollFd, nfds: u64, timeout: c_int) -> c_int;
        fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    }

    const IN_NONBLOCK: c_int = 0o4000;
    const IN_CLOEXEC: c_int = 0o2_000_000;
    const IN_MODIFY: u32 = 0x0002;
    const IN_ATTRIB: u32 = 0x0004;
    const IN_CLOSE_WRITE: u32 = 0x0008;
    const IN_MOVED_FROM: u32 = 0x0040;
    const IN_MOVED_TO: u32 = 0x0080;
    const IN_CREATE: u32 = 0x0100;
    const IN_DELETE: u32 = 0x0200;
    const IN_DELETE_SELF: u32 = 0x0400;
    const IN_MOVE_SELF: u32 = 0x0800;
    const POLLIN: i16 = 0x0001;
    /// What a change to a watched file or folder is: the kqueue notes the
    /// macOS watch asks for, written, extended, its attributes, deleted,
    /// renamed, and an entry created, moved or deleted in a folder.
    const MASK: u32 = IN_MODIFY
        | IN_ATTRIB
        | IN_CLOSE_WRITE
        | IN_MOVED_FROM
        | IN_MOVED_TO
        | IN_CREATE
        | IN_DELETE
        | IN_DELETE_SELF
        | IN_MOVE_SELF;

    pub struct Watch {
        queue: OwnedFd,
        path: PathBuf,
    }

    impl Watch {
        pub fn new(path: PathBuf) -> io::Result<Self> {
            // SAFETY: inotify_init1 takes flags and returns a new descriptor or -1.
            let fd = unsafe { inotify_init1(IN_NONBLOCK | IN_CLOEXEC) };
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: fd is a descriptor inotify_init1 just opened, owned by nothing else.
            let queue = unsafe { OwnedFd::from_raw_fd(fd) };
            let watch = Self { queue, path };
            watch.arm()?;
            Ok(watch)
        }

        /// Watches the path and its folder. A watch follows an inode, so a
        /// file replaced by a rename is watched anew; one already watched is
        /// left as it is.
        fn arm(&self) -> io::Result<()> {
            let folder = self.path.parent().map(PathBuf::from);
            let mut watched = 0;
            for path in [Some(self.path.clone()), folder].into_iter().flatten() {
                let Ok(name) = CString::new(path.as_os_str().as_bytes()) else {
                    continue;
                };
                // SAFETY: a valid descriptor and a NUL-terminated path.
                if unsafe { inotify_add_watch(self.queue.as_raw_fd(), name.as_ptr(), MASK) } >= 0 {
                    watched += 1;
                }
            }
            if watched == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("neither {} nor its folder is there", self.path.display()),
                ));
            }
            Ok(())
        }

        /// Reads every event queued, so the next wait sleeps until a new one.
        fn drain(&self) -> io::Result<()> {
            let mut buffer = [0u8; 4096];
            loop {
                // SAFETY: the buffer is valid for its length; the descriptor is non-blocking.
                let got = unsafe {
                    read(
                        self.queue.as_raw_fd(),
                        buffer.as_mut_ptr().cast(),
                        buffer.len(),
                    )
                };
                if got > 0 {
                    continue;
                }
                if got == 0 {
                    return Ok(());
                }
                let error = io::Error::last_os_error();
                return match error.kind() {
                    io::ErrorKind::WouldBlock => Ok(()),
                    io::ErrorKind::Interrupted => continue,
                    _ => Err(error),
                };
            }
        }

        pub fn wait(&mut self, timeout: Duration) -> io::Result<bool> {
            // poll counts milliseconds; a timeout under one still waits one.
            let mut millis = c_int::try_from(timeout.as_millis()).unwrap_or(c_int::MAX);
            if millis == 0 && !timeout.is_zero() {
                millis = 1;
            }
            let mut ready = PollFd {
                fd: self.queue.as_raw_fd(),
                events: POLLIN,
                revents: 0,
            };
            // SAFETY: one valid pollfd and a timeout in milliseconds.
            let got = unsafe { poll(&mut ready, 1, millis) };
            if got < 0 {
                let error = io::Error::last_os_error();
                return if error.kind() == io::ErrorKind::Interrupted {
                    Ok(false)
                } else {
                    Err(error)
                };
            }
            if got == 0 {
                return Ok(false);
            }
            self.drain()?;
            self.arm()?;
            Ok(true)
        }
    }
}
