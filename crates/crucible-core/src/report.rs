use std::fmt::Write as _;

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Human,
    Agent,
    Json,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Passed,
    Failed,
    Skipped,
    Error,
}

impl Outcome {
    fn glyph(self) -> &'static str {
        match self {
            Self::Passed => "PASS",
            Self::Failed => "FAIL",
            Self::Skipped => "SKIP",
            Self::Error => "ERROR",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Step {
    pub name: String,
    pub outcome: Outcome,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub duration_ms: u128,
}

impl Step {
    pub fn passed(name: impl Into<String>, exit_code: Option<i32>, duration_ms: u128) -> Self {
        Self {
            name: name.into(),
            outcome: Outcome::Passed,
            exit_code,
            detail: None,
            duration_ms,
        }
    }

    pub fn failed(
        name: impl Into<String>,
        exit_code: Option<i32>,
        detail: impl Into<String>,
        duration_ms: u128,
    ) -> Self {
        Self {
            name: name.into(),
            outcome: Outcome::Failed,
            exit_code,
            detail: Some(detail.into()),
            duration_ms,
        }
    }

    pub fn error(name: impl Into<String>, detail: impl Into<String>, duration_ms: u128) -> Self {
        Self {
            name: name.into(),
            outcome: Outcome::Error,
            exit_code: None,
            detail: Some(detail.into()),
            duration_ms,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub command: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub packages: Vec<String>,
    pub steps: Vec<Step>,
}

impl Report {
    pub fn new(command: impl Into<String>) -> Self {
        Self {
            command: command.into(),
            changed: Vec::new(),
            packages: Vec::new(),
            steps: Vec::new(),
        }
    }

    pub fn exit_code(&self) -> i32 {
        if self.steps.iter().any(|step| step.outcome == Outcome::Error) {
            2
        } else if self
            .steps
            .iter()
            .any(|step| step.outcome == Outcome::Failed)
        {
            1
        } else {
            0
        }
    }

    pub fn render(&self, format: Format) -> String {
        match format {
            Format::Human => self.human(),
            Format::Agent => self.agent(),
            Format::Json => self.json(),
        }
    }

    fn json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".to_string())
    }

    fn human(&self) -> String {
        let mut out = String::new();

        let _ = writeln!(out, "crucible: {}", self.command);

        if !self.changed.is_empty() {
            let _ = writeln!(out, "changed: {} file(s)", self.changed.len());
        }

        if !self.packages.is_empty() {
            let _ = writeln!(out, "packages: {}", self.packages.join(", "));
        }

        for step in &self.steps {
            let _ = writeln!(
                out,
                "\n{} {} ({}, {} ms, exit {})",
                step.outcome.glyph(),
                step.name,
                match step.outcome {
                    Outcome::Passed => "passed",
                    Outcome::Failed => "failed",
                    Outcome::Skipped => "skipped",
                    Outcome::Error => "error",
                },
                step.duration_ms,
                step.exit_code
                    .map(|code| code.to_string())
                    .unwrap_or_else(|| "n/a".to_string()),
            );

            if let Some(detail) = &step.detail {
                for line in detail.lines() {
                    let _ = writeln!(out, "  {line}");
                }
            }
        }

        let _ = writeln!(out, "\nresult: {}", self.summary());

        out
    }

    fn agent(&self) -> String {
        let mut out = String::new();

        for step in &self.steps {
            let _ = write!(
                out,
                "STEP name={} outcome={} exit={} duration_ms={}",
                escape(&step.name),
                step.outcome.glyph().to_lowercase(),
                step.exit_code
                    .map(|code| code.to_string())
                    .unwrap_or_else(|| "n/a".to_string()),
                step.duration_ms,
            );

            if let Some(detail) = &step.detail {
                let _ = write!(out, " detail=\"{}\"", escape(detail));
            }

            let _ = writeln!(out);
        }

        let _ = writeln!(out, "SUMMARY {}", self.summary());

        out
    }

    fn summary(&self) -> String {
        let failed = self
            .steps
            .iter()
            .filter(|step| step.outcome == Outcome::Failed)
            .count();
        let errored = self
            .steps
            .iter()
            .filter(|step| step.outcome == Outcome::Error)
            .count();

        format!(
            "status={} steps={} failed={} errored={}",
            match self.exit_code() {
                0 => "passed",
                1 => "failed",
                _ => "error",
            },
            self.steps.len(),
            failed,
            errored,
        )
    }
}

fn escape(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('"', "\\\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(steps: Vec<Step>) -> Report {
        let mut report = Report::new("cargo crucible");
        report.steps = steps;
        report
    }

    #[test]
    fn exit_code_is_the_worst_step() {
        let passed = report(vec![Step::passed("tests", Some(0), 1)]);
        assert_eq!(0, passed.exit_code());

        let failed = report(vec![Step::failed("tests", Some(1), "boom", 1)]);
        assert_eq!(1, failed.exit_code());

        let errored = report(vec![
            Step::failed("tests", Some(1), "boom", 1),
            Step::error("metadata", "no cargo", 1),
        ]);
        assert_eq!(2, errored.exit_code());
    }

    #[test]
    fn agent_format_is_one_line_per_step_and_escapes_detail() {
        let report = report(vec![Step::failed(
            "tests",
            Some(1),
            "line one\nline two",
            7,
        )]);
        let agent = report.render(Format::Agent);

        assert!(agent.contains("STEP name=tests outcome=fail exit=1 duration_ms=7"));
        assert!(agent.contains("line one\\nline two"));
        assert!(agent.contains("SUMMARY status=failed steps=1 failed=1 errored=0"));
    }

    #[test]
    fn json_format_round_trips() {
        let report = report(vec![Step::passed("tests", Some(0), 2)]);
        let json = report.render(Format::Json);
        let parsed: serde_json::Value = serde_json::from_str(&json).expect("valid json");

        assert_eq!("cargo crucible", parsed["command"]);
        assert_eq!("passed", parsed["steps"][0]["outcome"]);
    }

    #[test]
    fn human_format_names_every_step() {
        let report = report(vec![
            Step::passed("tests", Some(0), 2),
            Step::failed("cpd", Some(1), "a clone", 3),
        ]);
        let human = report.render(Format::Human);

        assert!(human.contains("PASS tests"));
        assert!(human.contains("FAIL cpd"));
        assert!(human.contains("result: status=failed"));
    }
}
