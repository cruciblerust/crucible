//! The lib's run report on the PHP side (`crucible-report`): `--format` prints
//! it on stdout in place of the run's own text, which goes to stderr then, and
//! `--report FORMAT=PATH` writes it to a file. Each check is a step, and the
//! tests are one step, `tests`, as cargo's are on the Rust side; the coverage
//! and the observed types are a step each when asked for.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use crucible_report::plugins::{Kind, Plugin, named};

#[cfg(test)]
use crucible_report::run::Outcome;
use crucible_report::run::{Format, Report, Step, Tool};

use crate::checks;

/// The PHP side as its reports name it: the published tool, as the Rust side
/// names it, so JUnit's `classname` and SARIF's links lead to this repository.
pub const TOOL: Tool = Tool {
    name: "cargo-crucible",
    uri: "https://github.com/cruciblerust/crucible",
};

/// The run reports a command line asks for.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Asked {
    /// The format stdout is in; `None` and `human` are the run's own text.
    pub format: Option<Format>,
    /// Each file and what writes it.
    pub reports: Vec<(Target, PathBuf)>,
}

/// What writes a report file: one of the lib's formats, or a report-format
/// plugin the root `crucible.toml` declares (`plugins`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Format(Format),
    Plugin(String),
}

impl Asked {
    /// Takes `flag`, with its `value`; `None` when the flag is not a report's.
    pub fn take(
        &mut self,
        flag: &str,
        value: impl FnOnce() -> Result<String, String>,
    ) -> Option<Result<(), String>> {
        let taken = match flag {
            "--format" => value().and_then(|name| {
                self.format = Some(format(&name)?);
                Ok(())
            }),
            "--report" => value().and_then(|target| {
                let (name, path) = target
                    .split_once('=')
                    .filter(|(name, path)| !name.is_empty() && !path.is_empty())
                    .ok_or_else(|| {
                        format!("--report takes FORMAT=PATH, for example junit=junit.xml, not {target:?}")
                    })?;
                let target = match Format::parse(name) {
                    Some(format) => Target::Format(format),
                    None => Target::Plugin(name.to_owned()),
                };
                self.reports.push((target, PathBuf::from(path)));
                Ok(())
            }),
            _ => return None,
        };
        Some(taken)
    }

    /// Whether stdout is the report's, so the run's own text goes to stderr.
    pub fn machine(&self) -> bool {
        self.format.is_some_and(|format| format != Format::Human)
    }

    /// Whether a report is asked for at all.
    pub fn any(&self) -> bool {
        self.machine() || !self.reports.is_empty()
    }
}

fn format(name: &str) -> Result<Format, String> {
    Format::parse(name).ok_or_else(|| {
        let names: Vec<&str> = Format::ALL.iter().map(|format| format.name()).collect();
        format!("no format {name:?}: the formats are {}", names.join(", "))
    })
}

fn milliseconds(seconds: f64) -> u128 {
    (seconds * 1000.0).round() as u128
}

/// A check as a step: `check NAME`, its outcome, why it did not pass.
pub fn check(finished: &checks::Finished) -> Step {
    let name = format!("check {}", finished.name);
    let ms = milliseconds(finished.duration);
    match finished.outcome {
        "pass" => Step::passed(name, Some(0), ms),
        "error" => Step::error(name, finished.reason.clone(), ms),
        _ => Step::failed(name, Some(1), finished.reason.clone(), ms),
    }
}

/// A step that passed or failed, `detail` what the run said of it.
pub fn step(name: &str, passed: bool, detail: &str, seconds: f64) -> Step {
    let ms = milliseconds(seconds);
    if passed {
        let mut step = Step::passed(name, Some(0), ms);
        step.detail = (!detail.trim().is_empty()).then(|| detail.to_owned());
        step
    } else {
        Step::failed(name, Some(1), detail.to_owned(), ms)
    }
}

/// The report of `steps`.
pub fn report(steps: Vec<Step>) -> Report {
    let mut report = Report::new("cargo-crucible", TOOL);
    report.steps = steps;
    report
}

/// Refuses a report file no format and no declared report-format plugin writes.
pub fn refuse_unknown(asked: &Asked, plugins: &BTreeMap<String, Plugin>) -> Result<(), String> {
    for (target, _) in &asked.reports {
        if let Target::Plugin(name) = target
            && named(plugins, Kind::ReportFormat, name).is_none()
        {
            let names: Vec<&str> = Format::ALL.iter().map(|format| format.name()).collect();
            return Err(format!(
                "no format or report-format plugin {name:?}: the formats are {}, and the plugins the root crucible.toml declares",
                names.join(", ")
            ));
        }
    }
    Ok(())
}

/// Prints the report on `out` when stdout is the report's, and writes each
/// file asked for, a path from `root`: a plugin's from the report's JSON.
pub fn write(
    asked: &Asked,
    report: &Report,
    root: &Path,
    plugins: &BTreeMap<String, Plugin>,
    out: &mut impl Write,
) -> Result<(), String> {
    let render = |format: Format| report.render_with(format, &|text: &str| text.to_owned());
    if let Some(format) = asked.format.filter(|_| asked.machine()) {
        out.write_all(render(format).as_bytes())
            .map_err(|e| format!("stdout: {e}"))?;
    }
    for (target, path) in &asked.reports {
        let format = match target {
            Target::Format(format) => *format,
            Target::Plugin(name) => {
                let plugin = named(plugins, Kind::ReportFormat, name)
                    .ok_or_else(|| format!("no report-format plugin {name:?}"))?;
                crucible_report::plugins::report(plugin, root, &render(Format::Json), path)
                    .map_err(|e| format!("{e:#}"))?;
                continue;
            }
        };
        let path = root.join(path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&path, render(format)).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_and_report_are_taken_and_checked() {
        let mut asked = Asked::default();
        assert_eq!(Some(Ok(())), asked.take("--format", || Ok("json".into())));
        assert_eq!(
            Some(Ok(())),
            asked.take("--report", || Ok("junit=out/junit.xml".into()))
        );
        assert_eq!(Some(Format::Json), asked.format);
        assert_eq!(
            vec![(
                Target::Format(Format::Junit),
                PathBuf::from("out/junit.xml")
            )],
            asked.reports
        );
        assert!(asked.machine() && asked.any());
        assert_eq!(
            Some(Ok(())),
            asked.take("--report", || Ok("html=out/run.html".into()))
        );
        assert_eq!(Target::Plugin("html".into()), asked.reports[1].0);
        assert!(
            refuse_unknown(&asked, &BTreeMap::new())
                .unwrap_err()
                .starts_with("no format or report-format plugin \"html\"")
        );

        let refused = |flag: &str, value: &str| {
            let mut asked = Asked::default();
            let value = value.to_owned();
            asked
                .take(flag, || Ok(value))
                .expect("a report flag")
                .expect_err("refused")
        };
        assert_eq!(
            "no format \"html\": the formats are human, agent, json, markdown, junit, sarif, ndjson, pdf",
            refused("--format", "html")
        );
        assert!(refused("--report", "junit").starts_with("--report takes FORMAT=PATH"));
        assert!(refused("--report", "=x.xml").starts_with("--report takes FORMAT=PATH"));
        assert_eq!(None, Asked::default().take("--jobs", || Ok("2".into())));
    }

    #[test]
    fn human_is_the_runs_own_text() {
        let asked = Asked {
            format: Some(Format::Human),
            reports: Vec::new(),
        };
        assert!(!asked.machine() && !asked.any());
    }

    #[test]
    fn checks_and_steps_keep_their_outcome() {
        let finished = |outcome: &'static str| checks::Finished {
            name: "phpstan".into(),
            outcome,
            duration: 1.5,
            gate: false,
            reason: "level 9: 2 errors".into(),
        };
        let pass = check(&finished("pass"));
        assert_eq!(
            ("check phpstan", Outcome::Passed, 1500),
            (pass.name.as_str(), pass.outcome, pass.duration_ms)
        );
        assert_eq!(Outcome::Failed, check(&finished("fail")).outcome);
        assert_eq!(Outcome::Error, check(&finished("error")).outcome);
        assert_eq!(
            Some("level 9: 2 errors".to_owned()),
            check(&finished("fail")).detail
        );

        let tests = step("tests", false, "FAIL  tests/A.crucible.md::it adds", 0.25);
        assert_eq!(
            (Outcome::Failed, Some(1), 250),
            (tests.outcome, tests.exit_code, tests.duration_ms)
        );
        let passed = step("tests", true, "", 0.0);
        assert_eq!((Outcome::Passed, None), (passed.outcome, passed.detail));
        assert_eq!(2, report(vec![pass, tests]).steps.len());
    }
}
