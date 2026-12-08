use std::collections::BTreeSet;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Human,
    Agent,
    Json,
    Markdown,
    Junit,
    Sarif,
    Ndjson,
    Pdf,
}

impl Format {
    pub fn name(self) -> &'static str {
        match self {
            Self::Human => "human",
            Self::Agent => "agent",
            Self::Json => "json",
            Self::Markdown => "markdown",
            Self::Junit => "junit",
            Self::Sarif => "sarif",
            Self::Ndjson => "ndjson",
            Self::Pdf => "pdf",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Passed,
    Failed,
    Skipped,
    Error,
    /// The tool the step needs is not installed (D-037).
    Missing,
}

impl Outcome {
    fn glyph(self) -> &'static str {
        match self {
            Self::Passed => "PASS",
            Self::Failed => "FAIL",
            Self::Skipped => "SKIP",
            Self::Error => "ERROR",
            Self::Missing => "MISSING",
        }
    }

    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::Skipped => "skipped",
            Self::Error => "error",
            Self::Missing => "missing",
        }
    }

    fn is_failure(self) -> bool {
        matches!(self, Self::Failed | Self::Error | Self::Missing)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Finding {
    pub rule: String,
    pub file: String,
    pub line: usize,
    pub message: String,
    #[serde(default = "default_severity")]
    pub severity: String,
}

fn default_severity() -> String {
    "error".to_string()
}

#[derive(Debug, Clone, Serialize)]
pub struct Step {
    pub name: String,
    pub outcome: Outcome,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub findings: Vec<Finding>,
    pub duration_ms: u128,
}

impl Step {
    pub fn passed(name: impl Into<String>, exit_code: Option<i32>, duration_ms: u128) -> Self {
        Self {
            name: name.into(),
            outcome: Outcome::Passed,
            exit_code,
            detail: None,
            findings: Vec::new(),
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
            findings: Vec::new(),
            duration_ms,
        }
    }

    /// The tool is not installed; the detail names it and its install command (D-037).
    pub fn missing(name: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            outcome: Outcome::Missing,
            exit_code: None,
            detail: Some(detail.into()),
            findings: Vec::new(),
            duration_ms: 0,
        }
    }

    pub fn error(name: impl Into<String>, detail: impl Into<String>, duration_ms: u128) -> Self {
        Self {
            name: name.into(),
            outcome: Outcome::Error,
            exit_code: None,
            detail: Some(detail.into()),
            findings: Vec::new(),
            duration_ms,
        }
    }

    pub fn skipped(name: impl Into<String>, detail: impl Into<String>, duration_ms: u128) -> Self {
        Self {
            name: name.into(),
            outcome: Outcome::Skipped,
            exit_code: None,
            detail: Some(detail.into()),
            findings: Vec::new(),
            duration_ms,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub command: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selection: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub executor: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub related: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub packages: Vec<String>,
    pub steps: Vec<Step>,
    /// `--reproducible` (D-041): what is written for machines leaves out
    /// what the run's timing decides.
    #[serde(skip)]
    pub reproducible: bool,
    /// The copy a reproducible report renders: no durations.
    #[serde(skip)]
    pub(crate) untimed: bool,
}

impl Report {
    pub fn new(command: impl Into<String>) -> Self {
        Self {
            command: command.into(),
            selection: None,
            executor: None,
            changed: Vec::new(),
            related: Vec::new(),
            packages: Vec::new(),
            steps: Vec::new(),
            reproducible: false,
            untimed: false,
        }
    }

    pub fn exit_code(&self) -> i32 {
        if self
            .steps
            .iter()
            .any(|step| matches!(step.outcome, Outcome::Error | Outcome::Missing))
        {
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
        // What is written for machines leaves out what the run's timing
        // decides; the console's `human` and JUnit keep it (D-041).
        if self.reproducible && !matches!(format, Format::Human | Format::Junit) {
            let mut untimed = self.clone();
            untimed.reproducible = false;
            untimed.untimed = true;
            for step in &mut untimed.steps {
                if let Some(detail) = &step.detail {
                    step.detail = Some(crate::reproducible::untimed_output(detail));
                }
            }
            return untimed.render(format);
        }

        match format {
            Format::Human => self.human(),
            Format::Agent => self.agent(),
            Format::Json => self.json(),
            Format::Markdown => self.markdown(),
            Format::Junit => self.junit(),
            Format::Sarif => self.sarif(),
            Format::Ndjson => self.ndjson(),
            Format::Pdf => crate::pdf::render(self),
        }
    }

    fn json(&self) -> String {
        let Ok(mut value) = serde_json::to_value(self) else {
            return "{}".to_string();
        };
        if self.untimed
            && let Some(steps) = value["steps"].as_array_mut()
        {
            for step in steps {
                if let Some(step) = step.as_object_mut() {
                    step.remove("duration_ms");
                }
            }
        }
        serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".to_string())
    }

    fn human(&self) -> String {
        let mut out = String::new();

        let _ = writeln!(out, "crucible: {}", self.command);

        if let Some(selection) = &self.selection {
            let _ = writeln!(out, "selection: {selection}");
        }

        if let Some(executor) = &self.executor {
            let _ = writeln!(out, "executor: {executor}");
        }

        if !self.changed.is_empty() {
            let _ = writeln!(out, "changed: {} file(s)", self.changed.len());
        }

        if !self.related.is_empty() {
            let _ = writeln!(out, "related: {} file(s)", self.related.len());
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
                step.outcome.word(),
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

            for finding in &step.findings {
                let _ = writeln!(
                    out,
                    "  {} {}:{} {}: {}",
                    finding.severity, finding.file, finding.line, finding.rule, finding.message
                );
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
                "STEP name={} outcome={} exit={}",
                escape(&step.name),
                step.outcome.glyph().to_lowercase(),
                step.exit_code
                    .map(|code| code.to_string())
                    .unwrap_or_else(|| "n/a".to_string()),
            );

            if !self.untimed {
                let _ = write!(out, " duration_ms={}", step.duration_ms);
            }

            if let Some(detail) = &step.detail {
                let _ = write!(out, " detail=\"{}\"", escape(detail));
            }

            let _ = writeln!(out);

            for finding in &step.findings {
                let _ = writeln!(
                    out,
                    "FINDING rule={} file={} line={} severity={} message=\"{}\"",
                    escape(&finding.rule),
                    escape(&finding.file),
                    finding.line,
                    escape(&finding.severity),
                    escape(&finding.message),
                );
            }
        }

        let _ = writeln!(out, "SUMMARY {}", self.summary());

        out
    }

    fn markdown(&self) -> String {
        let mut out = String::new();

        let _ = writeln!(out, "# {}", self.command);
        let _ = writeln!(out);
        let _ = writeln!(out, "**Status:** {}", self.status_word());

        if let Some(selection) = &self.selection {
            let _ = writeln!(out, "- **Selection:** {selection}");
        }

        if let Some(executor) = &self.executor {
            let _ = writeln!(out, "- **Executor:** {executor}");
        }

        if !self.changed.is_empty() {
            let _ = writeln!(
                out,
                "- **Changed files:** {}",
                self.changed
                    .iter()
                    .map(|file| format!("`{file}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }

        if !self.related.is_empty() {
            let _ = writeln!(
                out,
                "- **Related files:** {}",
                self.related
                    .iter()
                    .map(|file| format!("`{file}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }

        if !self.packages.is_empty() {
            let _ = writeln!(
                out,
                "- **Packages:** {}",
                self.packages
                    .iter()
                    .map(|package| format!("`{package}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }

        let _ = writeln!(out, "\n## Steps\n");
        if self.untimed {
            let _ = writeln!(out, "| Step | Outcome | Exit |");
            let _ = writeln!(out, "| --- | --- | --- |");
        } else {
            let _ = writeln!(out, "| Step | Outcome | Exit | Duration |");
            let _ = writeln!(out, "| --- | --- | --- | --- |");
        }

        for step in &self.steps {
            let exit = step
                .exit_code
                .map(|code| code.to_string())
                .unwrap_or_else(|| "n/a".to_string());

            if self.untimed {
                let _ = writeln!(
                    out,
                    "| {} | {} | {} |",
                    md_cell(&step.name),
                    step.outcome.word(),
                    exit,
                );
            } else {
                let _ = writeln!(
                    out,
                    "| {} | {} | {} | {} ms |",
                    md_cell(&step.name),
                    step.outcome.word(),
                    exit,
                    step.duration_ms,
                );
            }
        }

        for step in &self.steps {
            if step.detail.is_some() || !step.findings.is_empty() {
                let _ = writeln!(out, "\n### {}\n", step.name);
            }

            if let Some(detail) = &step.detail {
                let fence = code_fence(detail);
                let _ = writeln!(out, "{fence}text");
                let _ = writeln!(out, "{detail}");
                let _ = writeln!(out, "{fence}");
            }

            for finding in &step.findings {
                let _ = writeln!(
                    out,
                    "- **{}** `{}:{}` — {}",
                    finding.rule, finding.file, finding.line, finding.message
                );
            }
        }

        let _ = writeln!(out, "\n**Result:** {}", self.summary());

        out
    }

    fn junit(&self) -> String {
        let failures = self
            .steps
            .iter()
            .filter(|step| step.outcome == Outcome::Failed)
            .count();
        let errors = self
            .steps
            .iter()
            .filter(|step| step.outcome == Outcome::Error)
            .count();
        let skipped = self
            .steps
            .iter()
            .filter(|step| step.outcome == Outcome::Skipped)
            .count();
        let total = self.steps.iter().map(|step| step.duration_ms).sum::<u128>() as f64 / 1000.0;

        let mut out = String::new();
        let _ = writeln!(out, r#"<?xml version="1.0" encoding="UTF-8"?>"#);
        let _ = writeln!(
            out,
            r#"<testsuites name="{}" tests="{}" failures="{}" errors="{}" skipped="{}" time="{:.3}">"#,
            xml_attr(&self.command),
            self.steps.len(),
            failures,
            errors,
            skipped,
            total,
        );
        let _ = writeln!(
            out,
            r#"  <testsuite name="{}" tests="{}" failures="{}" errors="{}" skipped="{}" time="{:.3}">"#,
            xml_attr(&self.command),
            self.steps.len(),
            failures,
            errors,
            skipped,
            total,
        );

        for step in &self.steps {
            let time = step.duration_ms as f64 / 1000.0;

            match step.outcome {
                Outcome::Passed => {
                    let _ = writeln!(
                        out,
                        r#"    <testcase name="{}" classname="cargo-crucible" time="{:.3}"/>"#,
                        xml_attr(&step.name),
                        time,
                    );
                }
                Outcome::Skipped => {
                    let _ = writeln!(
                        out,
                        r#"    <testcase name="{}" classname="cargo-crucible" time="{:.3}">"#,
                        xml_attr(&step.name),
                        time,
                    );
                    let _ = writeln!(out, "      <skipped/>");
                    let _ = writeln!(out, "    </testcase>");
                }
                Outcome::Failed | Outcome::Error | Outcome::Missing => {
                    let tag = if step.outcome == Outcome::Failed {
                        "failure"
                    } else {
                        "error"
                    };
                    let message = match step.exit_code {
                        Some(code) => format!("{} (exit {code})", step.outcome.word()),
                        None => step.outcome.word().to_string(),
                    };

                    let _ = writeln!(
                        out,
                        r#"    <testcase name="{}" classname="cargo-crucible" time="{:.3}">"#,
                        xml_attr(&step.name),
                        time,
                    );

                    let mut detail = step.detail.clone().unwrap_or_default();
                    for finding in &step.findings {
                        if !detail.is_empty() {
                            detail.push('\n');
                        }
                        detail.push_str(&format!(
                            "{}:{} {}: {}",
                            finding.file, finding.line, finding.rule, finding.message
                        ));
                    }

                    if detail.is_empty() {
                        let _ =
                            writeln!(out, r#"      <{tag} message="{}"/>"#, xml_attr(&message),);
                    } else {
                        let _ = writeln!(
                            out,
                            r#"      <{tag} message="{}">{}</{tag}>"#,
                            xml_attr(&message),
                            xml_text(&detail),
                        );
                    }

                    let _ = writeln!(out, "    </testcase>");
                }
            }
        }

        let _ = writeln!(out, "  </testsuite>");
        let _ = writeln!(out, "</testsuites>");

        out
    }

    fn sarif(&self) -> String {
        let mut results = Vec::new();
        let mut finding_rules = BTreeSet::new();

        for step in &self.steps {
            if !step.findings.is_empty() {
                for finding in &step.findings {
                    finding_rules.insert(finding.rule.clone());
                    results.push(serde_json::json!({
                        "ruleId": &finding.rule,
                        "level": &finding.severity,
                        "message": { "text": &finding.message },
                        "locations": [{
                            "physicalLocation": {
                                "artifactLocation": { "uri": &finding.file },
                                "region": { "startLine": finding.line }
                            }
                        }],
                        "properties": {
                            "step": &step.name,
                            "severity": &finding.severity
                        }
                    }));
                }
                continue;
            }

            if !step.outcome.is_failure() {
                continue;
            }

            let rule = match step.outcome {
                Outcome::Failed => "crucible/failed-step",
                Outcome::Missing => "crucible/missing-tool",
                _ => "crucible/error-step",
            };
            let mut text = format!("{} {}", step.name, step.outcome.word());

            if let Some(code) = step.exit_code {
                let _ = write!(text, " (exit {code})");
            }

            if let Some(detail) = &step.detail {
                let _ = write!(text, ": {detail}");
            }

            let mut properties = serde_json::json!({
                "step": &step.name,
                "outcome": step.outcome.word(),
                "exitCode": step.exit_code,
                "durationMs": step.duration_ms,
                "detail": &step.detail
            });
            if self.untimed
                && let Some(properties) = properties.as_object_mut()
            {
                properties.remove("durationMs");
            }

            results.push(serde_json::json!({
                "ruleId": rule,
                "level": "error",
                "message": { "text": text },
                "locations": [{
                    "logicalLocations": [{
                        "fullyQualifiedName": &step.name,
                        "kind": "test"
                    }]
                }],
                "properties": properties
            }));
        }

        let mut rules = vec![
            serde_json::json!({
                "id": "crucible/failed-step",
                "name": "FailedStep",
                "shortDescription": { "text": "A Crucible step failed." },
                "helpUri": "https://github.com/cruciblerust/crucible"
            }),
            serde_json::json!({
                "id": "crucible/error-step",
                "name": "ErrorStep",
                "shortDescription": { "text": "A Crucible step could not run." },
                "helpUri": "https://github.com/cruciblerust/crucible"
            }),
            serde_json::json!({
                "id": "crucible/missing-tool",
                "name": "MissingTool",
                "shortDescription": { "text": "A tool a Crucible step needs is not installed." },
                "helpUri": "https://github.com/cruciblerust/crucible"
            }),
        ];

        for rule in finding_rules {
            rules.push(serde_json::json!({
                "id": rule,
                "name": rule,
                "shortDescription": { "text": "A Crucible finding." },
                "helpUri": "https://github.com/cruciblerust/crucible"
            }));
        }

        let document = serde_json::json!({
            "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
            "version": "2.1.0",
            "runs": [{
                "tool": {
                    "driver": {
                        "name": "cargo-crucible",
                        "informationUri": "https://github.com/cruciblerust/crucible",
                        "rules": rules
                    }
                },
                "results": results,
                "properties": {
                    "command": &self.command,
                    "selection": &self.selection,
                    "executor": &self.executor,
                    "changed": &self.changed,
                    "related": &self.related,
                    "packages": &self.packages,
                    "summary": self.summary()
                }
            }]
        });

        serde_json::to_string_pretty(&document).unwrap_or_else(|_| "{}".to_string())
    }

    fn ndjson(&self) -> String {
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
        let mut out = String::new();

        let run = serde_json::json!({
            "type": "run",
            "version": 1,
            "command": &self.command,
            "selection": &self.selection,
            "executor": &self.executor,
            "changed": &self.changed,
            "related": &self.related,
            "packages": &self.packages
        });
        let _ = writeln!(
            out,
            "{}",
            serde_json::to_string(&run).unwrap_or_else(|_| "{}".to_string())
        );

        for step in &self.steps {
            let mut value = serde_json::json!({
                "type": "step",
                "name": &step.name,
                "outcome": step.outcome
            });

            if !self.untimed {
                value["duration_ms"] = serde_json::json!(step.duration_ms);
            }

            if let Some(code) = step.exit_code {
                value["exit_code"] = serde_json::json!(code);
            }

            if let Some(detail) = &step.detail {
                value["detail"] = serde_json::json!(detail);
            }

            if !step.findings.is_empty() {
                value["findings"] = serde_json::json!(&step.findings);
            }

            let _ = writeln!(
                out,
                "{}",
                serde_json::to_string(&value).unwrap_or_else(|_| "{}".to_string())
            );
        }

        let summary = serde_json::json!({
            "type": "summary",
            "status": self.status_word(),
            "steps": self.steps.len(),
            "failed": failed,
            "errored": errored,
            "missing": self.count(Outcome::Missing)
        });
        let _ = writeln!(
            out,
            "{}",
            serde_json::to_string(&summary).unwrap_or_else(|_| "{}".to_string())
        );

        out
    }

    pub(crate) fn status_word(&self) -> &'static str {
        match self.exit_code() {
            0 => "passed",
            1 => "failed",
            _ if self.count(Outcome::Error) == 0 => "missing",
            _ => "error",
        }
    }

    fn count(&self, outcome: Outcome) -> usize {
        self.steps
            .iter()
            .filter(|step| step.outcome == outcome)
            .count()
    }

    pub(crate) fn summary(&self) -> String {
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
            "status={} steps={} failed={} errored={} missing={}",
            self.status_word(),
            self.steps.len(),
            failed,
            errored,
            self.count(Outcome::Missing),
        )
    }
}

fn md_cell(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('|', "\\|")
        .replace('\n', " ")
}

fn code_fence(value: &str) -> String {
    let mut longest = 0;
    let mut current = 0;

    for character in value.chars() {
        if character == '`' {
            current += 1;
            longest = longest.max(current);
        } else {
            current = 0;
        }
    }

    "`".repeat(longest.max(2) + 1)
}

fn xml_attr(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn xml_text(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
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

    /// One run's report: its step times and the times inside the output it quotes.
    fn timed_run(ms: u128, finished: &str, thread: &str) -> Report {
        let mut report = report(vec![
            Step::failed(
                "tests",
                Some(101),
                format!(
                    "thread 'tests::breaks' ({thread}) panicked at src/lib.rs:6:27:\n\
                     test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in {finished}"
                ),
                ms,
            ),
            Step::passed("doctests", Some(0), ms + 7),
        ]);
        report.reproducible = true;
        report
    }

    #[test]
    fn a_reproducible_report_for_machines_is_the_same_every_run() {
        let first = timed_run(164, "0.03s", "21001");
        let second = timed_run(159, "0.04s", "21043");

        for format in [
            Format::Agent,
            Format::Json,
            Format::Markdown,
            Format::Sarif,
            Format::Ndjson,
            Format::Pdf,
        ] {
            let text = first.render(format);
            assert_eq!(text, second.render(format), "{}", format.name());
            assert!(!text.contains("164"), "{}: {text}", format.name());
            assert!(!text.contains("finished in"), "{}: {text}", format.name());
            assert!(!text.contains("21001"), "{}: {text}", format.name());
        }
    }

    #[test]
    fn a_reproducible_report_leaves_durations_out_rather_than_zero() {
        let run = timed_run(164, "0.03s", "21001");

        let json: serde_json::Value =
            serde_json::from_str(&run.render(Format::Json)).expect("json");
        assert!(json["steps"][0].get("duration_ms").is_none());
        assert!(!run.render(Format::Agent).contains("duration_ms"));
        assert!(!run.render(Format::Markdown).contains("Duration"));
        assert!(!run.render(Format::Ndjson).contains("duration_ms"));
        assert!(!run.render(Format::Sarif).contains("durationMs"));
        assert!(!run.render(Format::Pdf).contains("DURATION"));
    }

    #[test]
    fn human_and_junit_keep_the_runs_times() {
        let run = timed_run(164, "0.03s", "21001");

        let human = run.render(Format::Human);
        assert!(human.contains("164 ms"), "{human}");
        assert!(human.contains("finished in 0.03s"), "{human}");
        assert!(run.render(Format::Junit).contains("time=\"0.164\""));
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

    #[test]
    fn markdown_format_has_a_table_and_the_detail() {
        let report = report(vec![
            Step::passed("tests", Some(0), 2),
            Step::failed("cpd", Some(1), "a clone", 3),
        ]);
        let markdown = report.render(Format::Markdown);

        assert!(markdown.contains("# cargo crucible"));
        assert!(markdown.contains("| tests | passed | 0 | 2 ms |"));
        assert!(markdown.contains("### cpd"));
        assert!(markdown.contains("```text\na clone\n```"));
        assert!(markdown.contains("**Result:** status=failed"));
    }

    #[test]
    fn junit_format_escapes_and_counts_outcomes() {
        let report = report(vec![
            Step::passed("tests", Some(0), 2),
            Step::failed("cpd<&", Some(1), "a < b & c", 3),
            Step::error("metadata", "no cargo", 4),
        ]);
        let junit = report.render(Format::Junit);

        assert!(junit.contains(r#"tests="3" failures="1" errors="1""#));
        assert!(junit.contains(r#"<testcase name="cpd&lt;&amp;""#));
        assert!(junit.contains(r#"<failure message="failed (exit 1)">a &lt; b &amp; c</failure>"#));
        assert!(junit.contains(r#"<error message="error">no cargo</error>"#));
    }

    #[test]
    fn sarif_format_has_one_result_per_failure() {
        let report = report(vec![
            Step::passed("tests", Some(0), 2),
            Step::failed("cpd", Some(1), "a clone", 3),
        ]);
        let sarif = report.render(Format::Sarif);
        let parsed: serde_json::Value = serde_json::from_str(&sarif).expect("valid sarif");

        assert_eq!("2.1.0", parsed["version"]);
        assert_eq!(
            "crucible/failed-step",
            parsed["runs"][0]["results"][0]["ruleId"]
        );
        assert_eq!(
            1,
            parsed["runs"][0]["results"]
                .as_array()
                .expect("results")
                .len()
        );
    }

    #[test]
    fn findings_are_structured_in_every_writer() {
        let mut step = Step::failed("laravel", Some(1), "1 finding(s)", 2);
        step.findings.push(Finding {
            rule: "route-handler".to_string(),
            file: "src/routes.rs".to_string(),
            line: 12,
            message: "missing handler".to_string(),
            severity: "error".to_string(),
        });
        let report = report(vec![step]);

        let json: serde_json::Value =
            serde_json::from_str(&report.render(Format::Json)).expect("json");
        assert_eq!("route-handler", json["steps"][0]["findings"][0]["rule"]);

        let agent = report.render(Format::Agent);
        assert!(agent.contains("FINDING rule=route-handler file=src/routes.rs line=12"));

        let sarif = report.render(Format::Sarif);
        let sarif: serde_json::Value = serde_json::from_str(&sarif).expect("sarif");
        assert_eq!("route-handler", sarif["runs"][0]["results"][0]["ruleId"]);
        assert_eq!(
            "src/routes.rs",
            sarif["runs"][0]["results"][0]["locations"][0]["physicalLocation"]["artifactLocation"]
                ["uri"]
        );

        assert!(
            report
                .render(Format::Markdown)
                .contains("- **route-handler**")
        );
        assert!(report.render(Format::Junit).contains("route-handler"));
        assert!(
            report
                .render(Format::Human)
                .contains("src/routes.rs:12 route-handler")
        );
    }

    #[test]
    fn ndjson_format_is_one_object_per_line() {
        let report = report(vec![
            Step::passed("tests", Some(0), 2),
            Step::failed("cpd", Some(1), "a clone", 3),
        ]);
        let ndjson = report.render(Format::Ndjson);
        let lines = ndjson.lines().collect::<Vec<_>>();

        assert_eq!(4, lines.len());
        assert_eq!(
            "run",
            serde_json::from_str::<serde_json::Value>(lines[0]).expect("run")["type"]
        );
        assert_eq!(
            "step",
            serde_json::from_str::<serde_json::Value>(lines[1]).expect("step")["type"]
        );
        assert_eq!(
            "summary",
            serde_json::from_str::<serde_json::Value>(lines[3]).expect("summary")["type"]
        );
    }
}
