//! Coverage and mutation numbers read from the tools' own JSON (D-035).
//! The tools measure; Crucible reads their totals and judges `--min`.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use serde_json::Value;

/// llvm-cov's line totals.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lines {
    pub count: u64,
    pub covered: u64,
    pub percent: f64,
}

/// The distinct lines of a `cargo llvm-cov report --lcov` document, each
/// counted once (D-035); `None` when it has no line.
pub fn lcov_lines(lcov: &str) -> Option<Lines> {
    let mut hits: HashMap<(&str, &str), bool> = HashMap::new();
    let mut file = "";

    for line in lcov.lines() {
        if let Some(path) = line.strip_prefix("SF:") {
            file = path;
        } else if let Some((number, count)) = line
            .strip_prefix("DA:")
            .and_then(|record| record.split_once(','))
        {
            let ran = count.split(',').next().is_some_and(|count| count != "0");
            *hits.entry((file, number)).or_default() |= ran;
        }
    }

    let count = hits.len() as u64;
    let covered = hits.values().filter(|ran| **ran).count() as u64;

    (count > 0).then_some(Lines {
        count,
        covered,
        percent: 100.0 * covered as f64 / count as f64,
    })
}

/// The line totals of a `cargo llvm-cov report --json --summary-only` document.
/// Anything not of llvm-cov's export type is not read. The step counts LCOV's
/// distinct lines instead (D-035); tests read this to measure the two apart.
#[cfg(test)]
pub fn lines(json: &str) -> Option<Lines> {
    totals(json, "lines")
}

/// One of the totals of llvm-cov's export; anything else is not read.
fn totals(json: &str, kind: &str) -> Option<Lines> {
    let document: Value = serde_json::from_str(json).ok()?;

    if document.get("type")?.as_str()? != "llvm.coverage.json.export" {
        return None;
    }

    let totals = document.get("data")?.get(0)?.get("totals")?.get(kind)?;

    Some(Lines {
        count: totals.get("count")?.as_u64()?,
        covered: totals.get("covered")?.as_u64()?,
        percent: totals.get("percent")?.as_f64()?,
    })
}

/// The branch totals of a `--branch` summary, in the same shape as the line totals (D-036).
pub fn branches(json: &str) -> Option<Lines> {
    totals(json, "branches")
}

/// The percentage as printed and as judged, PHP's `CoveragePercent` (D-035):
/// floored at two places, never rounded up, after rounding to six places, since
/// 8.07 × 100 is 806.999… in binary.
pub fn printed(percent: f64) -> f64 {
    ((percent * 100.0 * 1e6).round() / 1e6).floor() / 100.0
}

/// Whether the printed line coverage is below the floor.
pub fn below(lines: Lines, min: f64) -> bool {
    // A typed floor is a number someone wrote, rounded to two places, as in PHP.
    printed(lines.percent) < (min * 100.0).round() / 100.0
}

/// The coverage step's detail: `lines 80.00% (16/20)`, the branch and path
/// totals when collected, and the floor when one failed.
pub fn detail(
    lines: Lines,
    branches: Option<Lines>,
    paths: Option<Lines>,
    min: Option<f64>,
) -> String {
    named_detail("branches", lines, branches, paths, min)
}

/// The condition coverage step's detail: the same totals, with llvm-cov's
/// condition outcomes named as conditions (D-055).
pub fn condition_detail(
    lines: Lines,
    conditions: Option<Lines>,
    paths: Option<Lines>,
    min: Option<f64>,
) -> String {
    named_detail("conditions", lines, conditions, paths, min)
}

fn named_detail(
    label: &str,
    lines: Lines,
    parts: Option<Lines>,
    paths: Option<Lines>,
    min: Option<f64>,
) -> String {
    let mut total = format!(
        "lines {:.2}% ({}/{})",
        printed(lines.percent),
        lines.covered,
        lines.count
    );

    // A function without paths adds none; PHP leaves the total out then.
    let paths = paths.filter(|paths| paths.count > 0);
    for (label, part) in [(label, parts), ("paths", paths)] {
        if let Some(part) = part {
            total.push_str(&format!(
                ", {label} {:.2}% ({}/{})",
                printed(part.percent),
                part.covered,
                part.count
            ));
        }
    }

    match min {
        Some(min) if below(lines, min) => format!("{total}, below --min {min}"),
        _ => total,
    }
}

/// Hit counts by workspace-relative file and line, from `cargo llvm-cov report --lcov`.
pub type LineHits = HashMap<(String, u64), u64>;

/// The hit count of every line LCOV lists, its absolute `SF` made relative to the root.
pub fn line_hits(lcov: &str, root: &Path) -> LineHits {
    let mut hits = LineHits::new();
    let mut file = None;

    for line in lcov.lines() {
        if let Some(path) = line.strip_prefix("SF:") {
            let path = Path::new(path);
            file = Some(
                path.strip_prefix(root)
                    .unwrap_or(path)
                    .to_string_lossy()
                    .into_owned(),
            );
        } else if let Some(record) = line.strip_prefix("DA:")
            && let Some(file) = &file
            && let Some((number, count)) = record.split_once(',')
            && let (Ok(number), Ok(count)) = (number.parse(), count.parse::<u64>())
        {
            *hits.entry((file.clone(), number)).or_default() += count;
        } else if line == "end_of_record" {
            file = None;
        }
    }

    hits
}

/// The counts PHP's mutation score is made of (D-035).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MutationScore {
    pub caught: u64,
    pub timeout: u64,
    /// Missed on a line a test ran: escaped, in PHP's words.
    pub missed: u64,
    pub not_covered: u64,
    pub unviable: u64,
    /// Whether line hits were known; without them every missed mutant counts.
    pub coverage: bool,
}

impl MutationScore {
    /// `MSI 81.8% over 11 covered mutants (9 caught, 0 timed out, 2 missed; 5 not
    /// covered)`: detected (caught plus timed out) over covered (those plus
    /// missed), printed as PHP's `mutate` prints its MSI; 0 with nothing covered (D-035).
    pub fn detail(&self) -> String {
        let mut notes = Vec::new();
        if self.not_covered > 0 {
            notes.push(format!("{} not covered", self.not_covered));
        }
        if self.unviable > 0 {
            notes.push(format!("{} unviable", self.unviable));
        }
        if !self.coverage {
            notes.push("no coverage data".to_string());
        }

        let detected = self.caught + self.timeout;
        let judged = detected + self.missed;

        let notes = if notes.is_empty() {
            String::new()
        } else {
            format!("; {}", notes.join(", "))
        };
        let score = if judged == 0 {
            0.0
        } else {
            detected as f64 / judged as f64 * 100.0
        };

        format!(
            "MSI {score:.1}% over {judged} covered mutants ({} caught, {} timed out, {} missed{notes})",
            self.caught, self.timeout, self.missed
        )
    }
}

/// The score of `mutants.out/outcomes.json`. A missed mutant on a line LCOV
/// counted 0 times is not covered; an unviable mutant was never judged.
/// `previous` restores the mutants `--iterate` skipped (D-052).
pub fn mutation_score(
    json: &str,
    previous: Option<&str>,
    hits: Option<&LineHits>,
) -> Option<MutationScore> {
    let outcomes: Value = serde_json::from_str(json).ok()?;
    let count = |key: &str| outcomes.get(key).and_then(Value::as_u64);
    let (mut caught, mut timeout, mut missed, mut unviable) = (
        count("caught")?,
        count("timeout")?,
        count("missed")?,
        count("unviable")?,
    );
    let mut entries = outcomes
        .get("outcomes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();

    // `--iterate` reports only what it tested, and skips what it caught or
    // found unviable before; restore those outcomes to this run's score. A
    // failed baseline is not a resumed run, so it keeps its own numbers.
    let previous: Option<Value> = previous.and_then(|text| serde_json::from_str(text).ok());
    if let Some(previous) = &previous
        && baseline_passed(&outcomes)
    {
        let seen = entries
            .iter()
            .filter_map(|outcome| mutant_name(outcome))
            .collect::<BTreeSet<_>>();
        for outcome in previous
            .get("outcomes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(name) = mutant_name(outcome) else {
                continue;
            };
            if seen.contains(name) {
                continue;
            }
            match outcome["summary"].as_str() {
                Some("CaughtMutant") => caught += 1,
                Some("Timeout") => timeout += 1,
                Some("MissedMutant") => missed += 1,
                Some("Unviable") => unviable += 1,
                _ => {}
            }
            entries.push(outcome);
        }
    }

    let not_covered = match hits {
        Some(hits) => entries
            .into_iter()
            .filter(|outcome| outcome["summary"].as_str() == Some("MissedMutant"))
            .filter(|outcome| {
                let mutant = &outcome["scenario"]["Mutant"];
                match (
                    mutant["file"].as_str(),
                    mutant["span"]["start"]["line"].as_u64(),
                ) {
                    (Some(file), Some(line)) => hits.get(&(file.to_string(), line)) == Some(&0),
                    _ => false,
                }
            })
            .count() as u64,
        None => 0,
    };

    Some(MutationScore {
        caught,
        timeout,
        missed: missed.saturating_sub(not_covered),
        not_covered,
        unviable,
        coverage: hits.is_some(),
    })
}

/// A mutant's unique name, or `None` for the baseline entry.
fn mutant_name(outcome: &Value) -> Option<&str> {
    outcome["scenario"]["Mutant"]["name"].as_str()
}

fn baseline_passed(outcomes: &Value) -> bool {
    outcomes
        .get("outcomes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .any(|outcome| outcome["scenario"] == "Baseline" && outcome["summary"] == "Success")
}

/// Whether the mutants step passes: PHP's verdict, no escaped mutant, on
/// cargo-mutants' missed (2) and timed-out (3) exits; any other exit is the tool's.
pub fn mutants_passed(exit_code: Option<i32>, score: Option<&MutationScore>) -> bool {
    match (exit_code, score) {
        (Some(0), _) => true,
        (Some(2 | 3), Some(score)) => score.missed == 0,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_line_counts_once_where_llvm_covs_summary_counts_it_twice() {
        // Measured: this run's summary and LF/LH say 26/33; its DA records and
        // Cobertura say 25/32, line 26 holding a function and its closure.
        let lcov = include_str!("../tests/fixtures/clover/lcov.info").replace("\r\n", "\n");
        assert!(lcov.contains("LF:33\nLH:26"));

        let lines = super::lcov_lines(&lcov).expect("lines");
        assert_eq!((32, 25), (lines.count, lines.covered));
        assert_eq!(78.12, super::printed(lines.percent));
        assert_eq!(None, super::lcov_lines("SF:/a.rs\nend_of_record\n"));
    }

    use super::*;

    const COV: &str = include_str!("../tests/fixtures/llvm-cov/cov.json");
    const THIRD: &str = include_str!("../tests/fixtures/llvm-cov/third.json");

    #[test]
    fn line_totals_are_read_from_llvm_covs_json() {
        // 16 of 20 lines; 2 of 3 lines (66.66666666666666 in the JSON)
        assert_eq!(
            Some(Lines {
                count: 20,
                covered: 16,
                percent: 80.0
            }),
            lines(COV)
        );
        let third = lines(THIRD).expect("third");
        assert_eq!((3, 2), (third.count, third.covered));

        assert_eq!(None, lines("{}"));
        assert_eq!(None, lines(r#"{"type":"something.else","data":[]}"#));
    }

    #[test]
    fn the_floor_judges_the_printed_number_floored_as_in_php() {
        let third = lines(THIRD).expect("third");

        // PHP's CoveragePercent: 2 of 3 lines is 66.66%, never rounded up.
        assert_eq!(66.66, printed(third.percent));
        assert!(!below(third, 66.66));
        assert!(below(third, 66.67));
        assert!(!below(lines(COV).expect("cov"), 80.0));

        // An uncovered line never reads 100%, nor passes a floor of 100.
        let almost = Lines {
            count: 20_000,
            covered: 19_999,
            percent: 99.995,
        };
        assert_eq!(
            "lines 99.99% (19999/20000), below --min 100",
            detail(almost, None, None, Some(100.0))
        );

        // 8.07% is 806.999… hundredths in binary; PHP rounds to six places first.
        let binary = Lines {
            count: 10_000,
            covered: 807,
            percent: 8.07,
        };
        assert_eq!(8.07, printed(binary.percent));
    }

    #[test]
    fn the_detail_names_the_line_total_and_a_failed_floor() {
        let third = lines(THIRD).expect("third");
        assert_eq!("lines 66.66% (2/3)", detail(third, None, None, None));
        assert_eq!("lines 66.66% (2/3)", detail(third, None, None, Some(60.0)));
        assert_eq!(
            "lines 66.66% (2/3), below --min 70",
            detail(third, None, None, Some(70.0))
        );
    }

    const OUTCOMES: &str = include_str!("../tests/fixtures/mutants/outcomes.json");

    fn hits() -> LineHits {
        line_hits(
            include_str!("../tests/fixtures/llvm-cov/cov.lcov"),
            Path::new("/work/cov"),
        )
    }

    #[test]
    fn lcov_line_hits_are_keyed_by_the_workspace_relative_file() {
        let hits = hits();
        assert_eq!(Some(&4), hits.get(&("src/lib.rs".to_string(), 2)));
        assert_eq!(Some(&0), hits.get(&("src/lib.rs".to_string(), 16)));
        assert_eq!(None, hits.get(&("src/lib.rs".to_string(), 999)));
    }

    #[test]
    fn a_missed_mutant_on_a_line_no_test_ran_is_not_covered() {
        // 9 caught; 7 missed, 5 of them in `untested` (line 16, run 0 times): 9 / 11
        assert_eq!(
            Some("MSI 81.8% over 11 covered mutants (9 caught, 0 timed out, 2 missed; 5 not covered)".to_string()),
            mutation_score(OUTCOMES, None, Some(&hits())).map(|score| score.detail())
        );
    }

    #[test]
    fn branch_totals_join_the_detail_and_leave_the_floor_on_lines() {
        let json = include_str!("../tests/fixtures/llvm-cov/cov-branch.json");
        let (lines, branches) = (lines(json).expect("lines"), branches(json));
        assert_eq!(
            Some(Lines {
                count: 4,
                covered: 3,
                percent: 75.0
            }),
            branches
        );
        assert_eq!(
            "lines 80.00% (16/20), branches 75.00% (3/4)",
            detail(lines, branches, None, Some(80.0))
        );
        assert_eq!(
            "lines 80.00% (16/20), branches 75.00% (3/4), below --min 90",
            detail(lines, branches, None, Some(90.0))
        );
    }

    #[test]
    fn path_totals_follow_the_others_and_none_are_left_out() {
        let lines = Lines {
            count: 5,
            covered: 4,
            percent: 80.0,
        };
        let paths = |covered, count| Lines {
            count,
            covered,
            percent: 100.0 * covered as f64 / count.max(1) as f64,
        };
        assert_eq!(
            "lines 80.00% (4/5), paths 40.00% (2/5), below --min 90",
            detail(lines, None, Some(paths(2, 5)), Some(90.0))
        );
        assert_eq!(
            "lines 80.00% (4/5)",
            detail(lines, None, Some(paths(0, 0)), None)
        );
    }

    #[test]
    fn condition_totals_are_named_conditions() {
        let lines = Lines {
            count: 5,
            covered: 4,
            percent: 80.0,
        };
        let conditions = Lines {
            count: 4,
            covered: 3,
            percent: 75.0,
        };
        assert_eq!(
            "lines 80.00% (4/5), conditions 75.00% (3/4)",
            condition_detail(lines, Some(conditions), None, None)
        );
        assert_eq!(
            "lines 80.00% (4/5), conditions 75.00% (3/4), below --min 90",
            condition_detail(lines, Some(conditions), None, Some(90.0))
        );
    }

    #[test]
    fn the_mutation_score_is_detected_over_judged() {
        // No coverage data: every judged mutant counts, 9 / 16
        assert_eq!(
            Some("MSI 56.2% over 16 covered mutants (9 caught, 0 timed out, 7 missed; no coverage data)".to_string()),
            mutation_score(OUTCOMES, None, None).map(|score| score.detail())
        );
        assert_eq!(
            Some(
                "MSI 75.0% over 4 covered mutants (2 caught, 1 timed out, 1 missed; 4 unviable)"
                    .to_string()
            ),
            mutation_score(
                r#"{"caught":2,"timeout":1,"missed":1,"unviable":4,"outcomes":[]}"#,
                None,
                Some(&LineHits::new())
            )
            .map(|score| score.detail())
        );
        assert_eq!(
            Some(
                "MSI 0.0% over 0 covered mutants (0 caught, 0 timed out, 0 missed; 3 unviable)"
                    .to_string()
            ),
            mutation_score(
                r#"{"caught":0,"timeout":0,"missed":0,"unviable":3,"outcomes":[]}"#,
                None,
                Some(&LineHits::new())
            )
            .map(|score| score.detail())
        );
        assert_eq!(None, mutation_score("not json", None, None));
    }

    #[test]
    fn an_iterated_run_restores_the_outcomes_it_skipped() {
        let previous = r#"{
            "caught": 2, "timeout": 0, "missed": 0, "unviable": 1,
            "outcomes": [
                {"scenario": "Baseline", "summary": "Success"},
                {"scenario": {"Mutant": {"name": "a", "file": "src/lib.rs", "span": {"start": {"line": 1}}}}, "summary": "CaughtMutant"},
                {"scenario": {"Mutant": {"name": "b", "file": "src/lib.rs", "span": {"start": {"line": 2}}}}, "summary": "CaughtMutant"},
                {"scenario": {"Mutant": {"name": "u", "file": "src/lib.rs", "span": {"start": {"line": 3}}}}, "summary": "Unviable"}
            ]
        }"#;
        let current = r#"{
            "caught": 1, "timeout": 0, "missed": 1, "unviable": 0,
            "outcomes": [
                {"scenario": "Baseline", "summary": "Success"},
                {"scenario": {"Mutant": {"name": "b", "file": "src/lib.rs", "span": {"start": {"line": 2}}}}, "summary": "CaughtMutant"},
                {"scenario": {"Mutant": {"name": "m", "file": "src/lib.rs", "span": {"start": {"line": 4}}}}, "summary": "MissedMutant"}
            ]
        }"#;

        // b was tested again; a and the unviable one were skipped.
        assert_eq!(
            Some(
                "MSI 66.7% over 3 covered mutants (2 caught, 0 timed out, 1 missed; 1 unviable)"
                    .to_string()
            ),
            mutation_score(current, Some(previous), Some(&LineHits::new()))
                .map(|score| score.detail())
        );

        // A failed baseline is not a resumed run.
        let failed = r#"{"caught":0,"timeout":0,"missed":0,"unviable":0,"outcomes":[{"scenario":"Baseline","summary":"Failure"}]}"#;
        assert_eq!(
            Some("MSI 0.0% over 0 covered mutants (0 caught, 0 timed out, 0 missed)".to_string()),
            mutation_score(failed, Some(previous), Some(&LineHits::new()))
                .map(|score| score.detail())
        );
    }

    #[test]
    fn a_mutants_run_fails_only_when_a_covered_mutant_escaped() {
        let score = |missed, not_covered, timeout| MutationScore {
            caught: 2,
            timeout,
            missed,
            not_covered,
            unviable: 0,
            coverage: true,
        };

        // cargo-mutants exits 2 for any missed mutant, 3 for a timeout alone.
        assert!(mutants_passed(Some(2), Some(&score(0, 1, 0))));
        assert!(!mutants_passed(Some(2), Some(&score(2, 5, 0))));
        assert!(mutants_passed(Some(3), Some(&score(0, 0, 1))));
        assert!(!mutants_passed(Some(2), None));
        assert!(!mutants_passed(Some(4), Some(&score(0, 0, 0))));
        assert!(mutants_passed(Some(0), Some(&score(0, 0, 0))));
    }
}
