//! Crucible's own order and history (D-047): a seeded shuffle defined by
//! Crucible's code, and PHP Crucible's history-aware orders.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::catalog::Test;

/// PHP Crucible's `ResultCache::HISTORY_LIMIT`: outcomes kept per test, the rules'.
#[cfg(test)]
const HISTORY_LIMIT: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum OrderBy {
    Default,
    Reverse,
    Random,
    Defects,
    Duration,
    Size,
}

/// A test's outcome, as the history keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kept {
    Passed,
    Failed,
    Skipped,
}

impl Kept {
    /// The word the history keeps.
    pub fn word(self) -> &'static str {
        match self {
            Kept::Passed => "passed",
            Kept::Failed => "failed",
            Kept::Skipped => "skipped",
        }
    }

    /// The rules' word for a kept one.
    fn rules_word(word: &str) -> &str {
        match word {
            "passed" => "pass",
            "failed" => "fail",
            "skipped" => "skip",
            other => other,
        }
    }
}

/// Each test's recent outcomes and last duration, by id: the lib's history
/// (`crucible_rules::history`) in this side's words, at
/// `target/crucible/history.json`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct History(crucible_rules::history::History);

impl std::ops::Deref for History {
    type Target = crucible_rules::history::History;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl History {
    /// `target/crucible/history.json` under `root`.
    pub fn path(root: &Path) -> PathBuf {
        root.join("target").join("crucible").join("history.json")
    }

    /// The history, or an empty one when there is none or it is unreadable.
    pub fn load(root: &Path) -> Self {
        Self(crucible_rules::history::History::load(&Self::path(root)))
    }

    pub fn save(&self, root: &Path) -> Result<()> {
        let path = Self::path(root);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, self.0.text()?)
            .with_context(|| format!("could not write {}", path.display()))
    }

    /// Records a run of `id`: the outcome first, the oldest past the limit dropped.
    /// An unknown duration keeps the last one known (D-054).
    pub fn record(&mut self, id: &str, outcome: Kept, duration: Option<f64>, flaky: bool) {
        self.0.record(id, outcome.word(), duration, flaky);
    }

    /// PHP's defect score: failed 5, skipped 1, passed 0, each run further
    /// back counting half as much, the rules' severities and decay.
    pub fn defect_score(&self, id: &str) -> f64 {
        self.0.defect_score(id, Kept::rules_word)
    }
}

/// The lib's SplitMix64 and seeded shuffle, which the tests here hold to their sequence.
#[cfg(test)]
use crucible_rules::order::{SplitMix64, shuffle};

impl OrderBy {
    /// The order's name in the rules.
    fn name(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Reverse => "reverse",
            Self::Random => "random",
            Self::Defects => "defects",
            Self::Duration => "duration",
            Self::Size => "size",
        }
    }
}

/// A test with what the orders read of it, from the history.
struct Scored {
    test: Test,
    duration: f64,
    score: f64,
}

impl crucible_rules::order::Ordered for Scored {
    fn size(&self) -> Option<&str> {
        self.test.marks.size.as_deref()
    }
    fn duration(&self) -> f64 {
        self.duration
    }
    fn defect_score(&self) -> f64 {
        self.score
    }
}

/// `tests` in the order asked for, the lib's orders over this history.
pub fn order(tests: Vec<Test>, by: OrderBy, seed: u64, history: &History) -> Vec<Test> {
    let scored = tests
        .into_iter()
        .map(|test| {
            let id = test.id();
            Scored {
                duration: history.duration(&id),
                score: history.defect_score(&id),
                test,
            }
        })
        .collect();
    crucible_rules::order::order(scored, by.name(), seed)
        .expect("every OrderBy is an order the rules name")
        .into_iter()
        .map(|scored| scored.test)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{Marks, Target};

    fn test(name: &str, size: Option<&str>) -> Test {
        Test {
            executable: None,
            package: "app".to_string(),
            target: Target::Lib,
            name: name.to_string(),
            file: None,
            line: None,
            marks: Marks {
                size: size.map(str::to_string),
                ..Marks::default()
            },
        }
    }

    fn names(tests: &[Test]) -> Vec<&str> {
        tests.iter().map(|test| test.name.as_str()).collect()
    }

    fn suite() -> Vec<Test> {
        vec![
            test("a", Some("large")),
            test("b", None),
            test("c", Some("small")),
            test("d", Some("medium")),
        ]
    }

    #[test]
    fn splitmix64_gives_its_published_sequence() {
        // The reference sequence for seed 1234567 (Vigna's splitmix64.c).
        let mut random = SplitMix64::new(1234567);
        assert_eq!(6457827717110365317, random.next_u64());
        assert_eq!(3203168211198807973, random.next_u64());
        assert_eq!(9817491932198370423, random.next_u64());
    }

    #[test]
    fn a_seed_replays_its_permutation_and_another_differs() {
        let mut first = (0..20).collect::<Vec<_>>();
        let mut again = first.clone();
        let mut other = first.clone();
        shuffle(&mut first, 42);
        shuffle(&mut again, 42);
        shuffle(&mut other, 43);

        assert_eq!(first, again);
        assert_ne!(first, other);
        assert_ne!((0..20).collect::<Vec<_>>(), first);
        let mut sorted = first.clone();
        sorted.sort();
        assert_eq!((0..20).collect::<Vec<_>>(), sorted);
    }

    #[test]
    fn a_bounded_draw_stays_in_its_range() {
        let mut random = SplitMix64::new(7);
        for max in [0, 1, 2, 9, 1000] {
            for _ in 0..200 {
                assert!(random.below_or_equal(max) <= max);
            }
        }
    }

    #[test]
    fn reverse_and_size_orders() {
        assert_eq!(
            vec!["d", "c", "b", "a"],
            names(&order(suite(), OrderBy::Reverse, 0, &History::default()))
        );
        assert_eq!(
            vec!["c", "d", "a", "b"],
            names(&order(suite(), OrderBy::Size, 0, &History::default()))
        );
        assert_eq!(
            vec!["a", "b", "c", "d"],
            names(&order(suite(), OrderBy::Default, 0, &History::default()))
        );
    }

    #[test]
    fn the_history_keeps_eight_outcomes_newest_first() {
        let mut history = History::default();
        for run in 0..10 {
            let outcome = if run == 9 { Kept::Failed } else { Kept::Passed };
            history.record("app/lib::a", outcome, Some(run as f64), run == 3);
        }

        let entry = &history.tests["app/lib::a"];
        assert_eq!(HISTORY_LIMIT, entry.outcomes.len());
        assert_eq!(Kept::Failed.word(), entry.outcomes[0]);
        assert_eq!(Some(9.0), entry.duration);
        assert_eq!(1, entry.flaky);
    }

    #[test]
    fn defects_first_by_recency_weighted_severity_ties_to_the_shorter() {
        let mut history = History::default();
        // a: failed two runs ago, then passed: 0 + 5/2 = 2.5.
        history.record("app/lib::a", Kept::Failed, Some(1.0), false);
        history.record("app/lib::a", Kept::Passed, Some(1.0), false);
        // b: skipped last run: 1.
        history.record("app/lib::b", Kept::Skipped, Some(1.0), false);
        // c and d failed last run: 5 each; d is shorter.
        history.record("app/lib::c", Kept::Failed, Some(3.0), false);
        history.record("app/lib::d", Kept::Failed, Some(0.5), false);

        assert_eq!(2.5, history.defect_score("app/lib::a"));
        assert_eq!(
            vec!["d", "c", "a", "b"],
            names(&order(suite(), OrderBy::Defects, 0, &history))
        );
    }

    #[test]
    fn duration_runs_the_fastest_first_an_unknown_one_as_zero() {
        let mut history = History::default();
        history.record("app/lib::a", Kept::Passed, Some(3.0), false);
        history.record("app/lib::c", Kept::Passed, Some(1.0), false);
        history.record("app/lib::d", Kept::Passed, Some(2.0), false);

        assert_eq!(
            vec!["b", "c", "d", "a"],
            names(&order(suite(), OrderBy::Duration, 0, &history))
        );
    }

    #[test]
    fn random_is_the_seeds_shuffle() {
        let mut expected = suite();
        shuffle(&mut expected, 9);

        assert_eq!(
            names(&expected),
            names(&order(suite(), OrderBy::Random, 9, &History::default()))
        );
    }

    #[test]
    fn the_history_survives_a_save_and_an_unreadable_one_is_empty() {
        let directory = tempfile::tempdir().expect("tempdir");
        let mut history = History::default();
        history.record("app/lib::a", Kept::Failed, Some(0.25), false);
        history.record("app/lib::a", Kept::Passed, None, false);
        assert_eq!(
            Some(0.25),
            history.tests["app/lib::a"].duration,
            "an unknown time keeps the last"
        );
        history.save(directory.path()).expect("save");

        assert_eq!(history.tests, History::load(directory.path()).tests);
        std::fs::write(History::path(directory.path()), "not json").expect("write");
        assert!(History::load(directory.path()).tests.is_empty());
    }
}
