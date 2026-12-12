use serde::Deserialize;

/// The cpd JSON schema this build understands. cpd bumps it only when a field
/// is renamed or removed; added fields are compatible.
const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Deserialize)]
struct CpdReport {
    schema_version: u32,
    summary: Summary,
}

#[derive(Debug, Default, Deserialize)]
struct Summary {
    #[serde(default)]
    files: usize,
    #[serde(default)]
    lines: u64,
    #[serde(default)]
    duplicated_percent: f64,
    #[serde(default)]
    clones: usize,
    #[serde(default)]
    reordered_clones: usize,
    #[serde(default)]
    orphan_files: usize,
    #[serde(default)]
    orphan_handlers: usize,
    #[serde(default)]
    suppressed: usize,
}

/// A one-line summary of `cargo cpd --format json`, or `None` when the output
/// is not the schema this build knows. The caller falls back to the raw tail.
///
/// cpd owns the detection rules; this is the interop boundary, not a second
/// implementation of them.
pub fn summarize(stdout: &str) -> Option<String> {
    let report: CpdReport = serde_json::from_str(stdout).ok()?;

    if report.schema_version != SCHEMA_VERSION {
        return None;
    }

    let summary = report.summary;

    Some(format!(
        "clones={} reordered={} orphan_files={} orphan_handlers={} suppressed={} duplicated={:.2}% files={} lines={}",
        summary.clones,
        summary.reordered_clones,
        summary.orphan_files,
        summary.orphan_handlers,
        summary.suppressed,
        summary.duplicated_percent,
        summary.files,
        summary.lines,
    ))
}

/// The summary with the clones that touch a `.crucible.md` counted in it
/// (D-043), and those clones named one per line after it.
pub fn with_markdown(summary: String, markdown: &[String]) -> String {
    if markdown.is_empty() {
        return summary;
    }

    let counted = summary
        .split(' ')
        .map(|field| match field.strip_prefix("clones=") {
            Some(count) => match count.parse::<usize>() {
                Ok(count) => format!("clones={}", count + markdown.len()),
                Err(_) => field.to_string(),
            },
            None => field.to_string(),
        })
        .collect::<Vec<_>>()
        .join(" ");

    format!("{counted}\n{}", markdown.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_known_schema_becomes_one_line() {
        let json = r#"{
            "schema_version": 1,
            "summary": {
                "files": 28,
                "lines": 300,
                "duplicated_percent": 1.2,
                "clones": 1,
                "reordered_clones": 2,
                "orphan_files": 3,
                "orphan_handlers": 4,
                "suppressed": 5
            }
        }"#;

        assert_eq!(
            Some(
                "clones=1 reordered=2 orphan_files=3 orphan_handlers=4 suppressed=5 duplicated=1.20% files=28 lines=300"
                    .to_string()
            ),
            summarize(json)
        );
    }

    #[test]
    fn an_unknown_schema_or_garbage_is_not_claimed() {
        assert_eq!(None, summarize(r#"{"schema_version":2,"summary":{}}"#));
        assert_eq!(None, summarize("not json"));
        assert_eq!(None, summarize(r#"{"summary":{}}"#));
    }

    #[test]
    fn markdown_clones_are_counted_in_the_summary_and_named() {
        let summary = "clones=0 reordered=0 orphan_files=0 orphan_handlers=0 suppressed=0 duplicated=0.00% files=1 lines=7".to_string();
        let markdown = ["src/lib.rs:1-7 = tests/copy.crucible.md:4-10".to_string()];

        assert_eq!(
            "clones=1 reordered=0 orphan_files=0 orphan_handlers=0 suppressed=0 duplicated=0.00% files=1 lines=7\nsrc/lib.rs:1-7 = tests/copy.crucible.md:4-10",
            with_markdown(summary.clone(), &markdown)
        );
        assert_eq!(summary, with_markdown(summary.clone(), &[]));
    }
}
