use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

/// Which captured stream a line came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stream {
    Stdout,
    Stderr,
}

/// One process run to completion: the exit code and both streams.
#[derive(Debug, Clone)]
pub struct CommandOutput {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl CommandOutput {
    pub fn success(&self) -> bool {
        self.exit_code == Some(0)
    }

    /// The streams, stderr first, for a failure detail.
    pub fn output(&self) -> String {
        if self.stderr.trim().is_empty() {
            self.stdout.clone()
        } else if self.stdout.trim().is_empty() {
            self.stderr.clone()
        } else {
            format!("{}\n{}", self.stderr, self.stdout)
        }
    }
}

pub fn run(root: &Path, program: &str, args: &[String]) -> Result<CommandOutput> {
    run_with_env(root, program, args, &[])
}

pub fn run_with_env(
    root: &Path,
    program: &str,
    args: &[String],
    env: &[(String, String)],
) -> Result<CommandOutput> {
    let mut command = configured(root, program, args, env);
    let output = command
        .output()
        .with_context(|| format!("could not run `{program}`"))?;

    Ok(CommandOutput {
        exit_code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

/// Run a command and forward each output line as it arrives, while still
/// returning the complete streams for the report. Both pipes are drained on
/// their own threads, so a chatty child can never block on a full pipe.
pub fn run_streaming(
    root: &Path,
    program: &str,
    args: &[String],
    env: &[(String, String)],
    mut on_line: impl FnMut(Stream, &str),
) -> Result<CommandOutput> {
    let mut command = configured(root, program, args, env);
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("could not run `{program}`"))?;

    let stdout = child
        .stdout
        .take()
        .context("could not capture the command's stdout")?;
    let stderr = child
        .stderr
        .take()
        .context("could not capture the command's stderr")?;

    let (sender, receiver) = mpsc::channel();
    let stdout_reader = spawn_reader(stdout, Stream::Stdout, sender.clone());
    let stderr_reader = spawn_reader(stderr, Stream::Stderr, sender);

    let mut stdout = String::new();
    let mut stderr = String::new();

    for (stream, line) in receiver {
        match stream {
            Stream::Stdout => {
                stdout.push_str(&line);
                stdout.push('\n');
            }
            Stream::Stderr => {
                stderr.push_str(&line);
                stderr.push('\n');
            }
        }

        on_line(stream, &line);
    }

    let status = child.wait()?;
    let _ = stdout_reader.join();
    let _ = stderr_reader.join();

    Ok(CommandOutput {
        exit_code: status.code(),
        stdout,
        stderr,
    })
}

fn spawn_reader(
    stream: impl Read + Send + 'static,
    kind: Stream,
    sender: Sender<(Stream, String)>,
) -> JoinHandle<()> {
    thread::spawn(move || {
        for line in BufReader::new(stream).lines() {
            let Ok(line) = line else {
                break;
            };

            if sender.send((kind, line)).is_err() {
                break;
            }
        }
    })
}

/// Same contract as [`run_with_env`], but a command that runs past `timeout`
/// is killed and reported as timed out. The check output is captured, so the
/// pipes are drained on their own threads while the parent waits.
pub fn run_with_env_timeout(
    root: &Path,
    program: &str,
    args: &[String],
    env: &[(String, String)],
    timeout: Option<Duration>,
) -> Result<CommandOutput> {
    let Some(timeout) = timeout else {
        return run_with_env(root, program, args, env);
    };

    let mut command = configured(root, program, args, env);

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }

    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("could not run `{program}`"))?;

    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());
    let started = Instant::now();

    let status = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status);
        }

        if started.elapsed() >= timeout {
            // The check may have spawned children of its own; the process
            // group is what actually stops a hung build.
            #[cfg(unix)]
            unsafe {
                libc::kill(-(child.id() as i32), libc::SIGKILL);
            }
            #[cfg(not(unix))]
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }

        std::thread::sleep(Duration::from_millis(20));
    };

    let stdout = String::from_utf8_lossy(&stdout.join().unwrap_or_default()).into_owned();
    let stderr = String::from_utf8_lossy(&stderr.join().unwrap_or_default()).into_owned();

    let Some(status) = status else {
        bail!("timed out after {}s and was stopped", timeout.as_secs_f64());
    };

    Ok(CommandOutput {
        exit_code: status.code(),
        stdout,
        stderr,
    })
}

fn configured(root: &Path, program: &str, args: &[String], env: &[(String, String)]) -> Command {
    let mut command = Command::new(program);
    command.current_dir(root).args(args);

    for (key, value) in env {
        command.env(key, value);
    }

    command
}

fn drain(stream: Option<impl Read + Send + 'static>) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buffer = Vec::new();
        if let Some(mut stream) = stream {
            let _ = stream.read_to_end(&mut buffer);
        }
        buffer
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_command_past_its_deadline_is_stopped() {
        let args = vec!["-c".to_string(), "sleep 5".to_string()];
        let error = run_with_env_timeout(
            Path::new("."),
            "sh",
            &args,
            &[],
            Some(Duration::from_millis(100)),
        )
        .expect_err("timed out");

        assert!(error.to_string().contains("timed out"));
    }

    #[test]
    fn streaming_forwards_lines_and_keeps_both_streams() {
        let args = vec![
            "-c".to_string(),
            "printf 'one\\n'; printf 'two\\n' >&2".to_string(),
        ];
        let mut lines = Vec::new();

        let output = run_streaming(Path::new("."), "sh", &args, &[], |stream, line| {
            lines.push((stream, line.to_string()));
        })
        .expect("ran");

        assert!(output.success());
        assert!(output.stdout.contains("one"));
        assert!(output.stderr.contains("two"));
        assert!(
            lines
                .iter()
                .any(|(stream, line)| *stream == Stream::Stdout && line == "one")
        );
        assert!(
            lines
                .iter()
                .any(|(stream, line)| *stream == Stream::Stderr && line == "two")
        );
    }

    #[test]
    fn a_fast_command_is_not_timed_out() {
        let args = vec!["-c".to_string(), "printf ok".to_string()];
        let output = run_with_env_timeout(
            Path::new("."),
            "sh",
            &args,
            &[],
            Some(Duration::from_secs(5)),
        )
        .expect("ran");

        assert!(output.success());
        assert_eq!("ok", output.stdout);
    }
}
