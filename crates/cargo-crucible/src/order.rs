//! Crucible's own order and history (D-047): a seeded shuffle defined by
//! Crucible's code, and PHP Crucible's history-aware orders.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::catalog::Test;

/// PHP Crucible's `ResultCache::HISTORY_LIMIT`: outcomes kept per test.
pub const HISTORY_LIMIT: usize = 8;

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

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Newest first, at most `HISTORY_LIMIT`.
    pub outcomes: Vec<Kept>,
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

/// Each test's recent outcomes and last duration, by id.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct History {
    pub version: u32,
    pub tests: BTreeMap<String, Entry>,
}

impl History {
    /// `target/crucible/history.json` under `root`.
    pub fn path(root: &Path) -> PathBuf {
        root.join("target").join("crucible").join("history.json")
    }

    /// The history, or an empty one when there is none or it is unreadable.
    pub fn load(root: &Path) -> Self {
        std::fs::read_to_string(Self::path(root))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, root: &Path) -> Result<()> {
        let path = Self::path(root);
        let mut saved = self.clone();
        saved.version = 1;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, serde_json::to_string_pretty(&saved)? + "\n")
            .with_context(|| format!("could not write {}", path.display()))
    }

    /// Records a run of `id`: the outcome first, the oldest past the limit dropped.
    /// An unknown duration keeps the last one known (D-054).
    pub fn record(&mut self, id: &str, outcome: Kept, duration: Option<f64>, flaky: bool) {
        let entry = self.tests.entry(id.to_string()).or_default();
        entry.outcomes.insert(0, outcome);
        entry.outcomes.truncate(HISTORY_LIMIT);
        if duration.is_some() {
            entry.duration = duration;
        }
        if flaky {
            entry.flaky += 1;
        }
    }

    /// PHP's defect score: failed 5, skipped 1, passed 0, each run further
    /// back counting half as much.
    pub fn defect_score(&self, id: &str) -> f64 {
        let Some(entry) = self.tests.get(id) else {
            return 0.0;
        };
        let mut factor = 1.0;
        let mut score = 0.0;
        for outcome in &entry.outcomes {
            score += factor
                * match outcome {
                    Kept::Failed => 5.0,
                    Kept::Skipped => 1.0,
                    Kept::Passed => 0.0,
                };
            factor /= 2.0;
        }
        score
    }

    pub fn duration(&self, id: &str) -> f64 {
        self.tests
            .get(id)
            .and_then(|entry| entry.duration)
            .unwrap_or(0.0)
    }
}

/// SplitMix64: a PRNG defined by Crucible's code, so a seed's permutation
/// never depends on a library's internals.
pub struct SplitMix64(u64);

impl SplitMix64 {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A number in `0..=max`, without modulo bias.
    pub fn below_or_equal(&mut self, max: u64) -> u64 {
        if max == u64::MAX {
            return self.next_u64();
        }
        let range = max + 1;
        // Draws in the last partial block of `range` are refused.
        let limit = u64::MAX - u64::MAX % range;
        loop {
            let draw = self.next_u64();
            if draw < limit {
                return draw % range;
            }
        }
    }
}

/// Fisher–Yates from the end, as PHP Crucible's scheduler: `j` in `0..=i`.
pub fn shuffle<T>(items: &mut [T], seed: u64) {
    let mut random = SplitMix64::new(seed);
    for i in (1..items.len()).rev() {
        let j = random.below_or_equal(i as u64) as usize;
        items.swap(i, j);
    }
}

/// `tests` in the order asked for.
pub fn order(mut tests: Vec<Test>, by: OrderBy, seed: u64, history: &History) -> Vec<Test> {
    let size = |test: &Test| match test.marks.size.as_deref() {
        Some("small") => 1,
        Some("medium") => 2,
        Some("large") => 3,
        _ => 4,
    };
    // Sorts are stable: equal tests keep the default order, as PHP's usort.
    match by {
        OrderBy::Default => {}
        OrderBy::Reverse => tests.reverse(),
        OrderBy::Random => shuffle(&mut tests, seed),
        OrderBy::Size => tests.sort_by_key(size),
        OrderBy::Duration => tests.sort_by(|a, b| {
            history
                .duration(&a.id())
                .total_cmp(&history.duration(&b.id()))
        }),
        OrderBy::Defects => tests.sort_by(|a, b| {
            let (a, b) = (a.id(), b.id());
            history
                .defect_score(&b)
                .total_cmp(&history.defect_score(&a))
                .then(history.duration(&a).total_cmp(&history.duration(&b)))
        }),
    }
    tests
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
        assert_eq!(Kept::Failed, entry.outcomes[0]);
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
