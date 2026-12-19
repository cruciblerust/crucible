//! Warm workers: runners kept running, each handed one test file at a time
//! on stdin, as `PROTOCOL.md` says.
//!
//! How many: one starts at once; another starts only while the work left,
//! spread over the workers running, would take longer than a worker takes to
//! start and load its first file, up to `jobs`. A worker's start (its node, the project's Vite server
//! and plugins) costs about as much as a few hundred light test files, so a
//! fixed `jobs` of workers is slower than one on most suites: measured on 40
//! Vue component files, 0.26 s on one worker and 0.52 s on eight. The
//! measures are the first worker's own: its start, from its spawn to its
//! `ready` line (to its first file's end when it writes none), and the mean
//! time of a file after its first, which loads the project's modules cold
//! and so says nothing of the files after it.
//!
//! A worker that dies while it runs a file reports that file as ended with
//! no code and the worker's stderr, and a fresh worker takes the files left;
//! a worker that cannot start reports the file it was to run, never a silent
//! pass.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crucible_events::Frame;
use serde_json::Value;

/// What the workers say, as it comes.
#[derive(Debug)]
pub enum Said {
    /// An event a runner wrote.
    Event(Frame),
    /// A line on a runner's stdout that is neither an event nor a worker line.
    Stray { file: String, line: String },
    /// A file is done: the code it came to (0, or 2 when it did not load;
    /// none when its worker died or did not start) and what it wrote to
    /// stderr outside its tests.
    Done {
        file: String,
        code: Option<i32>,
        stderr: String,
    },
}

/// A worker's line beside the events (`PROTOCOL.md`).
#[derive(Debug, PartialEq, Eq)]
pub enum Line {
    /// `{"worker":"ready"}`: it has started and reads files.
    Ready,
    /// `{"worker":"done","file":...,"code":...,"stderr":...}`.
    Done {
        file: String,
        code: Option<i32>,
        stderr: String,
    },
}

/// The worker line `line` is, if it is one.
pub fn worker_line(line: &str) -> Option<Line> {
    let value: Value = serde_json::from_str(line).ok()?;
    match value.get("worker")?.as_str()? {
        "ready" => Some(Line::Ready),
        "done" => Some(Line::Done {
            file: value.get("file")?.as_str()?.to_owned(),
            code: value
                .get("code")
                .and_then(Value::as_i64)
                .and_then(|code| i32::try_from(code).ok()),
            stderr: value
                .get("stderr")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
        }),
        _ => None,
    }
}

/// The queue and what the workers measured, under one lock.
struct Shared {
    queue: VecDeque<String>,
    /// Workers running or starting.
    live: usize,
    /// What one more worker costs before it helps: the first worker's
    /// start, then its first file, which loads the project's modules cold.
    start: Option<Duration>,
    first: Option<Duration>,
    /// Files timed after a worker's first, and their time together.
    timed: u32,
    took: Duration,
}

impl Shared {
    /// Whether one more worker pays for its start: the work left, spread
    /// over the workers running, would outlast a start.
    fn wants_another(&self) -> bool {
        let (Some(start), Some(first), true) = (self.start, self.first, self.timed > 0) else {
            return false;
        };
        let cost = start + first;
        let mean = self.took / self.timed;
        let left = mean.saturating_mul(u32::try_from(self.queue.len()).unwrap_or(u32::MAX));
        left / u32::try_from(self.live.max(1)).unwrap_or(1) > cost
    }
}

struct Pool {
    shared: Mutex<Shared>,
    changed: Condvar,
}

impl Pool {
    fn lock(&self) -> std::sync::MutexGuard<'_, Shared> {
        self.shared
            .lock()
            .expect("no worker panics holding the pool")
    }

    fn next(&self) -> Option<String> {
        let file = self.lock().queue.pop_front();
        self.changed.notify_all();
        file
    }

    /// For a worker after the first: waits until it pays to start one, and
    /// returns whether it does (false: the queue ran out first).
    fn wait_for_need(&self) -> bool {
        let shared = self
            .changed
            .wait_while(self.lock(), |s| !s.queue.is_empty() && !s.wants_another())
            .expect("no worker panics holding the pool");
        let mut shared = shared;
        if shared.queue.is_empty() {
            return false;
        }
        shared.live += 1;
        true
    }

    fn started(&self, took: Duration) {
        let mut shared = self.lock();
        if shared.start.is_none() {
            shared.start = Some(took);
        }
        drop(shared);
        self.changed.notify_all();
    }

    fn first(&self, took: Duration) {
        let mut shared = self.lock();
        if shared.first.is_none() {
            shared.first = Some(took);
        }
        drop(shared);
        self.changed.notify_all();
    }

    fn timed(&self, took: Duration) {
        let mut shared = self.lock();
        shared.timed += 1;
        shared.took += took;
        drop(shared);
        self.changed.notify_all();
    }

    fn ended(&self) {
        self.lock().live -= 1;
        self.changed.notify_all();
    }
}

/// Runs `files` on up to `jobs` workers, each started by `command`, and
/// hands `said` everything they say. Returns once every file is done.
pub fn run<C, S>(command: C, files: Vec<String>, jobs: usize, said: S)
where
    C: Fn() -> Command + Send + Sync,
    S: Fn(Said) + Send + Sync,
{
    let pool = Pool {
        shared: Mutex::new(Shared {
            queue: VecDeque::from(files),
            live: 1,
            start: None,
            first: None,
            timed: 0,
            took: Duration::ZERO,
        }),
        changed: Condvar::new(),
    };
    thread::scope(|scope| {
        scope.spawn(|| worker(&command, &pool, &said));
        for _ in 1..jobs.max(1) {
            scope.spawn(|| {
                if pool.wait_for_need() {
                    worker(&command, &pool, &said);
                }
            });
        }
    });
}

/// A running worker: its stdin, its stdout as lines, its stderr drained.
struct Live {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: std::io::Split<BufReader<ChildStdout>>,
    stderr: Option<JoinHandle<String>>,
    spawned: Instant,
    /// Whether its start was measured yet.
    measured: bool,
    /// Files it has finished: the first is not timed, as it pays for
    /// loading the project's modules cold.
    ran: u32,
}

impl Live {
    fn start(command: &(impl Fn() -> Command + ?Sized)) -> Result<Self, String> {
        let mut built = command();
        let program = built.get_program().to_string_lossy().into_owned();
        let spawned = Instant::now();
        let mut child = built
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("{program} did not start: {e}"))?;
        // stderr is drained on its own thread, so a worker filling that pipe
        // never stalls while its stdout is read.
        let mut pipe = child.stderr.take().expect("stderr is piped");
        let stderr = thread::spawn(move || {
            let mut text = Vec::new();
            let _ = pipe.read_to_end(&mut text);
            String::from_utf8_lossy(&text).into_owned()
        });
        Ok(Self {
            stdin: child.stdin.take(),
            lines: BufReader::new(child.stdout.take().expect("stdout is piped")).split(b'\n'),
            stderr: Some(stderr),
            child,
            spawned,
            measured: false,
            ran: 0,
        })
    }

    /// Hands the worker `file` and relays what it says until the file is
    /// done. Returns false when the worker ended first: then `said` has had
    /// the file's end, with the worker's status and stderr.
    fn run(&mut self, file: &str, pool: &Pool, said: &(impl Fn(Said) + ?Sized)) -> bool {
        let handed = Instant::now();
        let sent = self.stdin.as_mut().is_some_and(|stdin| {
            stdin
                .write_all(format!("{file}\n").as_bytes())
                .and_then(|()| stdin.flush())
                .is_ok()
        });
        // Measured from when it was ready, or handed the file if later.
        let mut from = handed;
        if sent {
            for line in self.lines.by_ref() {
                let Ok(line) = line else { break };
                let line = String::from_utf8_lossy(&line).into_owned();
                if let Ok(frame) = Frame::parse(&line) {
                    said(Said::Event(frame));
                    continue;
                }
                match worker_line(&line) {
                    Some(Line::Ready) => {
                        if !self.measured {
                            self.measured = true;
                            pool.started(self.spawned.elapsed());
                        }
                        from = from.max(Instant::now());
                    }
                    Some(Line::Done {
                        file: done,
                        code,
                        stderr,
                    }) if done == file => {
                        self.ran += 1;
                        if self.measured {
                            if self.ran > 1 {
                                pool.timed(from.elapsed());
                            } else {
                                pool.first(from.elapsed());
                            }
                        } else {
                            // No ready line: its start is its first file's end.
                            self.measured = true;
                            pool.started(self.spawned.elapsed());
                            pool.first(Duration::ZERO);
                        }
                        said(Said::Done {
                            file: done,
                            code,
                            stderr,
                        });
                        return true;
                    }
                    _ => said(Said::Stray {
                        file: file.to_owned(),
                        line,
                    }),
                }
            }
        }
        let (code, stderr) = self.end();
        said(Said::Done {
            file: file.to_owned(),
            code: None,
            stderr: format!(
                "the worker ended while it ran this file ({}){}{stderr}",
                code.map_or_else(|| "no exit code".to_owned(), |code| format!("exit {code}")),
                if stderr.is_empty() { "" } else { "\n" }
            ),
        });
        false
    }

    /// Closes its stdin, waits for it, and returns its exit code and stderr.
    fn end(&mut self) -> (Option<i32>, String) {
        drop(self.stdin.take());
        let code = self.child.wait().ok().and_then(|status| status.code());
        let stderr = self
            .stderr
            .take()
            .and_then(|handle| handle.join().ok())
            .unwrap_or_default();
        (code, stderr)
    }
}

fn worker<C, S>(command: &C, pool: &Pool, said: &S)
where
    C: Fn() -> Command + Send + Sync,
    S: Fn(Said) + Send + Sync,
{
    let mut live: Option<Live> = None;
    while let Some(file) = pool.next() {
        if live.is_none() {
            match Live::start(command) {
                Ok(started) => live = Some(started),
                Err(why) => {
                    said(Said::Done {
                        file,
                        code: None,
                        stderr: why,
                    });
                    continue;
                }
            }
        }
        let running = live.as_mut().expect("a worker is live here");
        if !running.run(&file, pool, said) {
            live = None;
        }
    }
    if let Some(mut running) = live {
        let (code, stderr) = running.end();
        // A worker that ends badly after its last file says so as a stray line.
        if code != Some(0) && !stderr.trim().is_empty() {
            said(Said::Stray {
                file: "the worker".to_owned(),
                line: stderr,
            });
        }
    }
    pool.ended();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shared(queued: usize, live: usize, start_ms: Option<u64>, timed: &[u64]) -> Shared {
        Shared {
            queue: (0..queued).map(|i| i.to_string()).collect(),
            live,
            start: start_ms.map(Duration::from_millis),
            first: start_ms.map(|_| Duration::from_millis(50)),
            timed: u32::try_from(timed.len()).unwrap(),
            took: Duration::from_millis(timed.iter().sum()),
        }
    }

    #[test]
    fn another_worker_starts_only_when_the_work_left_outlasts_a_start() {
        // Nothing measured yet: wait.
        assert!(!shared(100, 1, None, &[]).wants_another());
        assert!(!shared(100, 1, Some(200), &[]).wants_another());
        // 40 files of 2 ms left on one worker: 80 ms, under a 200 ms start.
        assert!(!shared(40, 1, Some(200), &[2, 2]).wants_another());
        // 40 files of 100 ms: 4 s, far over it.
        assert!(shared(40, 1, Some(200), &[100]).wants_another());
        // The same work spread over 30 workers: 133 ms each, under it.
        assert!(!shared(40, 30, Some(200), &[100]).wants_another());
        // 37 files of 4.5 ms: 167 ms, over a 120 ms start but under the
        // start and the 50 ms cold first file a new worker pays.
        let mut light = shared(37, 1, Some(120), &[]);
        light.timed = 2;
        light.took = Duration::from_micros(9000);
        assert!(!light.wants_another());
    }

    #[test]
    fn a_worker_line_is_ready_or_done_and_nothing_else() {
        assert_eq!(
            worker_line(r#"{"worker":"ready","via":"node"}"#),
            Some(Line::Ready)
        );
        assert_eq!(
            worker_line(r#"{"worker":"done","file":"a.test.js","code":2,"stderr":"x"}"#),
            Some(Line::Done {
                file: "a.test.js".to_owned(),
                code: Some(2),
                stderr: "x".to_owned()
            })
        );
        assert_eq!(worker_line(r#"{"worker":"other"}"#), None);
        assert_eq!(worker_line(r#"{"event":"test:start"}"#), None);
        assert_eq!(worker_line("not json"), None);
    }
}
