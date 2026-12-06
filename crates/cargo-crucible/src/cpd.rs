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
}
