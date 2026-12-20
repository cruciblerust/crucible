//! The checks a run declares, run before its tests (Crucible's D-204): a
//! check's failure makes the tests' verdict worth little, so it is said
//! first. They run at once, each on a thread of its own, and are reported
//! by name.
//!
//! A check never judges itself: it presents facts and crucible holds them
//! to the one requirement its tool has (D-072, D-078). A command passes on
//! exit 0; PHPStan when it reports nothing; phpcpd when it finds exactly
//! the clones declared, so a clone removed is noticed as one added is. A
//! check that cannot reach a verdict (not started, killed at its timeout,
//! no report) errors. Both fail the run.

use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crucible_php::Runner;
use serde_json::Value;

use crate::declared::Check;

/// How many findings a failed check lists: a wall of them buries the count.
const SHOWN: usize = 20;

/// What a check came to.
pub struct Finished {
    pub name: String,
    /// `pass`, `fail` or `error`, the rules' words.
    pub outcome: &'static str,
    pub duration: f64,
    /// A gating check stops the run before its tests when it does not pass.
    pub gate: bool,
    /// Why it did not pass, then what it found or printed.
    pub reason: String,
}

/// Runs every check at once and returns what each came to, by name.
pub fn run<'a>(
    checks: impl IntoIterator<Item = (&'a String, &'a Check)>,
    runner: &Runner,
    php: &str,
    root: &Path,
    bootstrap: Option<&Path>,
) -> Vec<Finished> {
    thread::scope(|scope| {
        let running: Vec<_> = checks
            .into_iter()
            .map(|(name, check)| {
                scope.spawn(move || {
                    let started = Instant::now();
                    let (outcome, reason) = match check {
                        Check::Command { argv, timeout, .. } => command(argv, *timeout, root),
                        Check::Phpstan {
                            configuration,
                            memory_limit,
                            ..
                        } => phpstan(php, root, configuration, memory_limit.as_deref(), runner),
                        Check::Phpcpd {
                            settings, clones, ..
                        } => phpcpd(runner, php, root, bootstrap, settings, *clones),
                    };
                    Finished {
                        name: name.clone(),
                        outcome,
                        duration: started.elapsed().as_secs_f64(),
                        gate: check.gate(),
                        reason,
                    }
                })
            })
            .collect();
        running
            .into_iter()
            .map(|check| check.join().expect("a check thread never panics"))
            .collect()
    })
}

/// One line a check, then what did not pass under it.
pub fn report(out: &mut impl Write, finished: &[Finished]) -> io::Result<()> {
    for check in finished {
        if check.outcome == "pass" {
            writeln!(out, "check {}: pass, {:.2} s", check.name, check.duration)?;
        } else {
            writeln!(
                out,
                "{:<5} check {}, {:.2} s",
                check.outcome.to_uppercase(),
                check.name,
                check.duration
            )?;
            for line in check.reason.lines() {
                writeln!(out, "      {line}")?;
            }
        }
    }
    Ok(())
}

/// The command's exit code, with what it printed when that is not 0.
fn command(argv: &[String], timeout: Option<f64>, root: &Path) -> (&'static str, String) {
    let spawned = Command::new(&argv[0])
        .args(&argv[1..])
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(why) => return ("error", format!("{} did not start: {why}", argv[0])),
    };
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        thread::spawn(move || {
            let mut text = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut text);
            }
            String::from_utf8_lossy(&text).into_owned()
        })
    };
    let stdout = drain(
        child
            .stdout
            .take()
            .map(|pipe| Box::new(pipe) as Box<dyn Read + Send>),
    );
    let stderr = drain(
        child
            .stderr
            .take()
            .map(|pipe| Box::new(pipe) as Box<dyn Read + Send>),
    );

    let deadline = timeout.map(|seconds| Instant::now() + Duration::from_secs_f64(seconds));
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if deadline.is_some_and(|deadline| Instant::now() >= deadline) => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            Ok(None) => thread::sleep(Duration::from_millis(10)),
            Err(_) => break None,
        }
    };
    let printed = format!(
        "{}{}",
        stdout.join().unwrap_or_default(),
        stderr.join().unwrap_or_default()
    );
    match status.map(|status| status.code()) {
        Some(Some(0)) => ("pass", String::new()),
        Some(Some(code)) => ("fail", format!("exit {code}\n{}", printed.trim_end())),
        Some(None) => (
            "error",
            format!("ended by a signal\n{}", printed.trim_end()),
        ),
        None => (
            "error",
            format!(
                "killed after {} s, its timeout\n{}",
                timeout.unwrap_or_default(),
                printed.trim_end()
            ),
        ),
    }
}

fn toml_path(path: &Path) -> String {
    path.display().to_string().replace('\\', "/")
}

/// The project's PHPStan, in the one argument shape checks and type tests share.
pub(crate) fn phpstan_command(
    php: &str,
    root: &Path,
    configuration: &Path,
    memory_limit: Option<&str>,
    runner: &Runner,
) -> Command {
    let mut command = Command::new(php);
    command.arg(root.join("vendor/bin/phpstan")).args([
        "analyse",
        "--error-format=json",
        "--no-progress",
        "--no-interaction",
    ]);
    if let Some(limit) = memory_limit {
        command.arg(format!("--memory-limit={limit}"));
    }
    command
        .arg(format!("--configuration={}", configuration.display()))
        .arg(format!(
            "--autoload-file={}",
            runner.dir().join("phpstan/autoload.php").display()
        ))
        .current_dir(root)
        .stdin(Stdio::null());
    command
}

/// How many findings PHPStan reports, against none.
fn phpstan(
    php: &str,
    root: &Path,
    configuration: &str,
    memory_limit: Option<&str>,
    runner: &Runner,
) -> (&'static str, String) {
    let binary = root.join("vendor/bin/phpstan");
    if !binary.is_file() {
        return (
            "error",
            format!("PHPStan is not installed at {}", binary.display()),
        );
    }
    // Include the project's configuration and Crucible's extension (stubs and
    // assertion narrowing) in one wrapper, so a project needs no extra wiring.
    let user = {
        let path = Path::new(configuration);
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            root.join(path)
        }
    };
    let wrapper = root.join(".crucible.cache/phpstan.neon");
    let extension = runner.dir().join("phpstan/extension.neon");
    let config = match (
        user.is_file(),
        fs::create_dir_all(wrapper.parent().unwrap_or(root)),
    ) {
        (true, Ok(())) => {
            // The extension first, so a project's own parameters (such as
            // crucibleCoverage.path: null) can override its defaults.
            let text = format!(
                "includes:\n  - {}\n  - {}\n",
                toml_path(&extension),
                toml_path(&user)
            );
            match fs::write(&wrapper, text) {
                Ok(()) => wrapper.clone(),
                Err(_) => user.clone(),
            }
        }
        _ => user,
    };
    let output = phpstan_command(php, root, &config, memory_limit, runner).output();
    let output = match output {
        Ok(output) => output,
        Err(why) => return ("error", format!("{php} did not start PHPStan: {why}")),
    };
    let Ok(report) = serde_json::from_slice::<Value>(&output.stdout) else {
        return (
            "error",
            format!(
                "PHPStan wrote no report\n{}",
                String::from_utf8_lossy(&output.stderr).trim_end()
            ),
        );
    };
    let Some(files) = report.get("files").and_then(Value::as_object) else {
        return ("error", "PHPStan's report has no files".to_owned());
    };

    // The findings that belong to no file first: a configuration problem, an ignore matching nothing.
    let mut found: Vec<String> = report
        .get("errors")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    for (file, entry) in files {
        let file = Path::new(file)
            .strip_prefix(root)
            .map_or_else(|_| file.clone(), |inside| inside.display().to_string());
        for message in entry
            .get("messages")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let text = message
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let line = message.get("line").and_then(Value::as_u64).unwrap_or(0);
            let identifier = message
                .get("identifier")
                .and_then(Value::as_str)
                .map(|id| format!(" [{id}]"))
                .unwrap_or_default();
            found.push(format!("{file}:{line}  {text}{identifier}"));
        }
    }
    if found.is_empty() {
        ("pass", String::new())
    } else {
        ("fail", claim(0, found.len(), &found))
    }
}

/// How many clones phpcpd-next finds, against the number declared.
fn phpcpd(
    runner: &Runner,
    php: &str,
    root: &Path,
    bootstrap: Option<&Path>,
    settings: &Value,
    clones: u64,
) -> (&'static str, String) {
    let output = runner
        .duplication(php, root, bootstrap, &settings.to_string())
        .stdin(Stdio::null())
        .output();
    let output = match output {
        Ok(output) => output,
        Err(why) => return ("error", format!("{php} did not start: {why}")),
    };
    let answer = serde_json::from_slice::<Value>(&output.stdout).ok();
    let (Some(found), Some(places)) = (
        answer
            .as_ref()
            .and_then(|answer| answer.get("clones"))
            .and_then(Value::as_u64),
        answer
            .as_ref()
            .and_then(|answer| answer.get("places"))
            .and_then(Value::as_array),
    ) else {
        return (
            "error",
            format!(
                "phpcpd gave no answer\n{}",
                String::from_utf8_lossy(&output.stderr).trim_end()
            ),
        );
    };
    if found == clones {
        return ("pass", String::new());
    }
    let places: Vec<String> = places
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    ("fail", claim(clones, found, &places))
}

/// A claim that did not hold: what was expected, what was found, and where.
fn claim(
    expected: impl std::fmt::Display,
    actual: impl std::fmt::Display,
    found: &[String],
) -> String {
    let mut lines = vec![format!("expected {expected}, found {actual}")];
    lines.extend(found.iter().take(SHOWN).cloned());
    if found.len() > SHOWN {
        lines.push(format!("... and {} more", found.len() - SHOWN));
    }
    lines.join("\n")
}
