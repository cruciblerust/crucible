//! Coverage and mutation numbers read from the tools' own JSON (D-035).
//! The tools measure; Crucible reads their totals and judges `--min`.

use serde_json::Value;

/// llvm-cov's line totals.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lines {
    pub count: u64,
    pub covered: u64,
    pub percent: f64,
}

/// The line totals of a `cargo llvm-cov report --json --summary-only` document.
/// Anything not of llvm-cov's export type is not read.
pub fn lines(json: &str) -> Option<Lines> {
    let document: Value = serde_json::from_str(json).ok()?;

    if document.get("type")?.as_str()? != "llvm.coverage.json.export" {
        return None;
    }

    let lines = document.get("data")?.get(0)?.get("totals")?.get("lines")?;

    Some(Lines {
        count: lines.get("count")?.as_u64()?,
        covered: lines.get("covered")?.as_u64()?,
        percent: lines.get("percent")?.as_f64()?,
    })
}

/// The percentage as llvm-cov prints it: two places.
pub fn printed(percent: f64) -> f64 {
    format!("{percent:.2}").parse().unwrap_or(percent)
}

/// Whether the printed line coverage is below the floor.
pub fn below(lines: Lines, min: f64) -> bool {
    printed(lines.percent) < min
}

/// The coverage step's detail: `lines 80.00% (16/20)`, and the floor when one failed.
pub fn detail(lines: Lines, min: Option<f64>) -> String {
    let total = format!(
        "lines {:.2}% ({}/{})",
        lines.percent, lines.covered, lines.count
    );

    match min {
        Some(min) if below(lines, min) => format!("{total}, below --min {min}"),
        _ => total,
    }
}

/// The mutation score of `mutants.out/outcomes.json`:
/// `score 56.25% (9 caught, 0 timed out, 7 missed)`. Detected is caught plus
/// timed out, judged is those plus missed; an unviable mutant is not judged.
pub fn mutation_score(json: &str) -> Option<String> {
    let outcomes: Value = serde_json::from_str(json).ok()?;
    let count = |key: &str| outcomes.get(key).and_then(Value::as_u64);
    let (caught, timeout, missed, unviable) = (
        count("caught")?,
        count("timeout")?,
        count("missed")?,
        count("unviable")?,
    );

    let unviable_note = if unviable > 0 {
        format!("; {unviable} unviable")
    } else {
        String::new()
    };
    let judged = caught + timeout + missed;

    if judged == 0 {
        return Some(format!("no mutant was judged ({unviable} unviable)"));
    }

    let score = (caught + timeout) as f64 / judged as f64 * 100.0;

    Some(format!(
        "score {score:.2}% ({caught} caught, {timeout} timed out, {missed} missed{unviable_note})"
    ))
}

#[cfg(test)]
mod tests {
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
    fn the_floor_judges_the_printed_number() {
        let third = lines(THIRD).expect("third");

        // llvm-cov prints 66.67% and its own --fail-under-lines 66.67 fails.
        assert_eq!(66.67, printed(third.percent));
        assert!(!below(third, 66.67));
        assert!(below(third, 66.68));
        assert!(!below(lines(COV).expect("cov"), 80.0));
    }

    #[test]
    fn the_detail_names_the_line_total_and_a_failed_floor() {
        let third = lines(THIRD).expect("third");
        assert_eq!("lines 66.67% (2/3)", detail(third, None));
        assert_eq!("lines 66.67% (2/3)", detail(third, Some(60.0)));
        assert_eq!(
            "lines 66.67% (2/3), below --min 70",
            detail(third, Some(70.0))
        );
    }

    #[test]
    fn the_mutation_score_is_detected_over_judged() {
        // caught 9, missed 7, timeout 0, unviable 0: 9 / 16
        assert_eq!(
            Some("score 56.25% (9 caught, 0 timed out, 7 missed)".to_string()),
            mutation_score(include_str!("../tests/fixtures/mutants/outcomes.json"))
        );
        assert_eq!(
            Some("score 75.00% (2 caught, 1 timed out, 1 missed; 4 unviable)".to_string()),
            mutation_score(r#"{"caught":2,"timeout":1,"missed":1,"unviable":4}"#)
        );
        assert_eq!(
            Some("no mutant was judged (3 unviable)".to_string()),
            mutation_score(r#"{"caught":0,"timeout":0,"missed":0,"unviable":3}"#)
        );
        assert_eq!(None, mutation_score("not json"));
    }
}
