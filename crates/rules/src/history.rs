//! Each test's recent outcomes and last duration, by id (D-047): PHP
//! Crucible's result cache, `{"version": 1, "tests": {id: {"outcomes": [...],
//! "duration": seconds}}}`, newest outcome first, at most the rules' history
//! limit, with the runs a test passed only on a retry as `flaky` when there
//! were any. The outcomes are each side's words; the defect score reads them
//! through the rules' outcomes. Where the file lives and how it is written
//! are each side's.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::rules;

/// The format's version, which a saved history carries.
pub const VERSION: u32 = 1;

/// One test's history.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Newest first, at most the rules' history limit.
    pub outcomes: Vec<String>,
    /// The last run's duration, in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
    /// Runs in which the test passed only on a retry.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub flaky: u32,
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

/// Each test's entry, by id.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct History {
    pub version: u32,
    pub tests: BTreeMap<String, Entry>,
}

impl History {
    /// The history `path` holds, or an empty one when there is none or it is
    /// unreadable: a history only ever helps a run, never fails it.
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// The history as its file holds it, at this format's version.
    pub fn text(&self) -> serde_json::Result<String> {
        let mut saved = self.clone();
        saved.version = VERSION;
        Ok(serde_json::to_string_pretty(&saved)? + "\n")
    }

    /// Records a run of `id` as `outcome`, first, the oldest past the limit
    /// dropped. An unknown duration keeps the last one known (D-054).
    pub fn record(&mut self, id: &str, outcome: &str, duration: Option<f64>, flaky: bool) {
        let entry = self.tests.entry(id.to_owned()).or_default();
        entry.outcomes.insert(0, outcome.to_owned());
        entry.outcomes.truncate(rules().history.limit);
        if duration.is_some() {
            entry.duration = duration;
        }
        if flaky {
            entry.flaky += 1;
        }
    }

    /// The rules' defect score of `id`'s outcomes, each read as the rules'
    /// word `rules_word` gives it; a word the rules do not hold counts as
    /// nothing. A test never seen scores 0.
    pub fn defect_score<'a>(&'a self, id: &str, rules_word: impl Fn(&'a str) -> &'a str) -> f64 {
        let Some(entry) = self.tests.get(id) else {
            return 0.0;
        };
        let rules = rules();
        let mut weight = 1.0;
        let mut score = 0.0;
        for outcome in entry.outcomes.iter().take(rules.history.limit) {
            let severity = rules
                .outcome(rules_word(outcome))
                .map_or(0.0, |outcome| f64::from(outcome.severity));
            score += weight * severity;
            weight *= rules.history.decay;
        }
        score
    }

    /// `id`'s last duration, in seconds; 0 for one never measured.
    pub fn duration(&self, id: &str) -> f64 {
        self.tests
            .get(id)
            .and_then(|entry| entry.duration)
            .unwrap_or(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same(word: &str) -> &str {
        word
    }

    /// The Rust side's words, read as the rules'.
    fn rules_word(word: &str) -> &str {
        match word {
            "passed" => "pass",
            "failed" => "fail",
            "skipped" => "skip",
            other => other,
        }
    }

    #[test]
    fn the_history_keeps_the_limit_newest_first() {
        let mut history = History::default();
        for run in 0..10 {
            let outcome = if run == 9 { "fail" } else { "pass" };
            history.record("a", outcome, Some(f64::from(run)), run == 3);
        }
        let entry = &history.tests["a"];
        assert_eq!(rules().history.limit, entry.outcomes.len());
        assert_eq!("fail", entry.outcomes[0]);
        assert_eq!(Some(9.0), entry.duration);
        assert_eq!(1, entry.flaky);

        history.record("a", "pass", None, false);
        assert_eq!(
            9.0,
            history.duration("a"),
            "an unknown duration keeps the last"
        );
        assert_eq!(0.0, history.duration("never"));
    }

    #[test]
    fn the_defect_score_is_the_rules_through_each_sides_words() {
        let mut history = History::default();
        // Newest first: fail, then skip, then error.
        for outcome in ["error", "skip", "fail"] {
            history.record("php", outcome, Some(1.0), false);
        }
        assert_eq!(5.0 + 0.5 + 1.5, history.defect_score("php", same));

        let mut rust = History::default();
        rust.record("rust", "passed", None, false);
        rust.record("rust", "failed", None, false);
        assert_eq!(5.0, rust.defect_score("rust", rules_word));
        assert_eq!(
            0.0,
            rust.defect_score("rust", same),
            "words the rules lack count as nothing"
        );
        assert_eq!(0.0, history.defect_score("never", same));
    }

    #[test]
    fn the_text_is_php_crucibles_result_cache_and_reads_back() {
        let mut history = History::default();
        history.record("tests/A.crucible.md::it adds", "pass", Some(0.25), false);
        let text = history.text().expect("text");
        assert_eq!(
            "{\n  \"version\": 1,\n  \"tests\": {\n    \"tests/A.crucible.md::it adds\": {\n      \"outcomes\": [\n        \"pass\"\n      ],\n      \"duration\": 0.25\n    }\n  }\n}\n",
            text
        );

        let directory =
            std::env::temp_dir().join(format!("crucible-history-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("directory");
        let path = directory.join("results.json");
        std::fs::write(&path, &text).expect("write");
        assert_eq!(history.tests, History::load(&path).tests);
        std::fs::write(&path, "not json").expect("write");
        assert!(History::load(&path).tests.is_empty());
        std::fs::remove_dir_all(&directory).expect("remove");
    }
}
