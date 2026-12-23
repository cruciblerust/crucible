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

use crate::declared::{Check, Declared};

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
#[allow(clippy::too_many_arguments)]
pub fn run<'a>(
    checks: impl IntoIterator<Item = (&'a String, &'a Check)>,
    runner: &Runner,
    php: &str,
    root: &Path,
    bootstrap: Option<&Path>,
    php_version: &str,
    cache_dir: &Path,
    cache_enabled: bool,
    declared: &Declared,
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
                        } => phpstan(
                            php,
                            root,
                            configuration,
                            memory_limit.as_deref(),
                            runner,
                            php_version,
                            cache_dir,
                            cache_enabled,
                            declared,
                        ),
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
#[allow(clippy::too_many_arguments)]
fn phpstan(
    php: &str,
    root: &Path,
    configuration: &str,
    memory_limit: Option<&str>,
    runner: &Runner,
    php_version: &str,
    cache_dir: &Path,
    cache_enabled: bool,
    declared: &Declared,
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
            // Rewrite only when it changed: PHPStan's own cache keys on files.
            match fs::read_to_string(&wrapper) {
                Ok(existing) if existing == text => wrapper.clone(),
                _ => match fs::write(&wrapper, text) {
                    Ok(()) => wrapper.clone(),
                    Err(_) => user.clone(),
                },
            }
        }
        _ => user.clone(),
    };
    let fingerprint = cache_enabled.then(|| {
        phpstan_fingerprint(
            php_version,
            root,
            &config,
            &user,
            &binary,
            runner,
            memory_limit,
            cache_dir,
            declared,
        )
    });
    let cache_file = fingerprint.as_ref().map(|fingerprint| {
        cache_dir
            .join("checks")
            .join(format!("phpstan-{}.json", &fingerprint[..32.min(fingerprint.len())]))
    });
    if let Some(path) = &cache_file
        && let Ok(text) = fs::read_to_string(path)
        && let Ok(stored) = serde_json::from_str::<Value>(&text)
        && stored["fingerprint"].as_str() == fingerprint.as_deref()
        && stored["outcome"].as_str() == Some("pass")
    {
        return ("pass", String::new());
    }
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
    let result = if found.is_empty() {
        ("pass", String::new())
    } else {
        ("fail", claim(0, found.len(), &found))
    };
    if let (Some(path), Some(fingerprint)) = (&cache_file, &fingerprint) {
        if result.0 == "pass" {
            let stored = serde_json::json!({
                "version": 1,
                "fingerprint": fingerprint,
                "outcome": result.0,
            });
            if let Ok(text) = serde_json::to_string_pretty(&stored) {
                let _ = crate::cache::replace(path, &(text + "\n"));
            }
        } else {
            let _ = fs::remove_file(path);
        }
    }
    result
}

/// A fingerprint of everything a PHPStan check reads: the PHP version, the
/// configuration and Crucible's extension, the binary, the project's PHP tree
/// and the coverage/observed-type artifacts its extension consults.
#[allow(clippy::too_many_arguments)]
fn phpstan_fingerprint(
    php_version: &str,
    root: &Path,
    config: &Path,
    user: &Path,
    binary: &Path,
    runner: &Runner,
    memory_limit: Option<&str>,
    cache_dir: &Path,
    declared: &Declared,
) -> String {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(crate::cache::WRITER.as_bytes());
    bytes.push(0);
    bytes.extend_from_slice(php_version.as_bytes());
    bytes.push(0);
    bytes.extend_from_slice(memory_limit.unwrap_or_default().as_bytes());
    bytes.push(0);
    let mut files = vec![
        config.to_path_buf(),
        user.to_path_buf(),
        root.join("composer.json"),
        root.join("composer.lock"),
        root.join("vendor/composer/installed.json"),
        root.join("vendor/composer/autoload_classmap.php"),
        cache_dir.join("coverage-lines.json"),
        cache_dir.join("coverage-map.json"),
        cache_dir.join("observed-types.json"),
    ];
    files.sort();
    files.dedup();
    for path in files {
        bytes.extend_from_slice(path.to_string_lossy().as_bytes());
        bytes.push(0);
        if let Ok(content) = fs::read(&path) {
            bytes.extend_from_slice(crate::cache::sha256::hex(&content).as_bytes());
        }
        bytes.push(0);
    }
    // The runner's staged PHPStan files: extension, stubs and autoloader.
    hash_tree(&runner.dir().join("phpstan"), &mut bytes);
    // A project's own PHPStan configuration can include sibling neon files.
    hash_neon(root, root, &mut bytes);
    // Binary identity without reading a multi-megabyte phar every run.
    bytes.extend_from_slice(binary.to_string_lossy().as_bytes());
    if let Ok(meta) = fs::metadata(binary) {
        bytes.extend_from_slice(&meta.len().to_le_bytes());
        if let Ok(modified) = meta.modified()
            && let Ok(since) = modified.duration_since(std::time::UNIX_EPOCH)
        {
            bytes.extend_from_slice(&since.as_nanos().to_le_bytes());
        }
    }
    bytes.push(0);
    // Analyzed source and data, exactly as PHP's result cache hashes it.
    bytes.extend_from_slice(
        crate::result_cache::project_php(root, &declared.source, false).as_bytes(),
    );
    crate::cache::sha256::hex(&bytes)
}

fn hash_tree(dir: &Path, bytes: &mut Vec<u8>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            hash_tree(&path, bytes);
        } else if path.is_file() {
            bytes.extend_from_slice(path.to_string_lossy().as_bytes());
            bytes.push(0);
            if let Ok(content) = fs::read(&path) {
                bytes.extend_from_slice(crate::cache::sha256::hex(&content).as_bytes());
            }
            bytes.push(0);
        }
    }
}

fn hash_neon(root: &Path, dir: &Path, bytes: &mut Vec<u8>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
    entries.sort();
    for path in entries {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        if path.is_dir() {
            if name.starts_with('.')
                || matches!(
                    name.as_str(),
                    "vendor" | "node_modules" | "target" | "storage"
                )
            {
                continue;
            }
            hash_neon(root, &path, bytes);
        } else if path.is_file() && (name.ends_with(".neon") || name.ends_with(".neon.dist")) {
            let relative = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy();
            bytes.extend_from_slice(relative.as_bytes());
            bytes.push(0);
            if let Ok(content) = fs::read(&path) {
                bytes.extend_from_slice(crate::cache::sha256::hex(&content).as_bytes());
            }
            bytes.push(0);
        }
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
