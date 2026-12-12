//! The run report (D-036), the lib's (`crucible-report`): `render` writes it with
//! this side's untiming, which knows cargo's and nextest's times.

pub use crucible_report::run::*;

/// The Rust side as its reports name it: cargo-crucible's name and site.
pub const TOOL: Tool = Tool {
    name: "cargo-crucible",
    uri: "https://github.com/cruciblerust/crucible",
};

/// The report written in a format, with cargo's and nextest's times left out
/// of a reproducible report's details (D-041).
pub trait Render {
    fn render(&self, format: Format) -> String;
}

impl Render for Report {
    fn render(&self, format: Format) -> String {
        self.render_with(format, &crate::reproducible::untimed_output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::fixtures::report;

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
}
