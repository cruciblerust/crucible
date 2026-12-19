//! The rules crucible runs by, read from `rules.json`, which is built into
//! the crate.
//!
//! The file holds data only: what a test can end as, how a history weighs
//! into a defect score, the orders and sizes, the exit codes and the event
//! envelope. Code that needs one of these asks [`rules`] for it and never
//! writes the value itself, so a rule changes in one place.

use std::sync::LazyLock;

pub mod config;
pub mod embed;
pub mod frontmatter;
pub mod glob;
pub mod history;
pub mod order;
pub mod schema;

use serde::Deserialize;

/// The format of `rules.json` this crate reads.
pub const VERSION: u32 = 1;

/// Every rule in `rules.json`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    pub version: u32,
    pub outcomes: Vec<Outcome>,
    pub history: History,
    pub orders: Vec<String>,
    pub sizes: Vec<Size>,
    pub exit: Vec<Exit>,
    pub events: Events,
}

/// What a test can end as.
#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Outcome {
    /// The word every stream, history and count uses.
    pub name: String,
    /// Its rank in the `defects` order: the higher, the earlier.
    pub severity: u32,
    /// Whether a stop on defect stops on it.
    pub defect: bool,
}

/// How much of a test's past is kept, and how it weighs.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct History {
    /// Outcomes kept per test, newest first.
    pub limit: usize,
    /// What each older run counts against the one after it.
    pub decay: f64,
}

/// A test's size and its rank in the `size` order, smallest first.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Size {
    pub name: String,
    pub rank: u32,
}

/// What an exit code says.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Exit {
    pub code: i32,
    pub means: String,
}

/// The live event stream.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Events {
    /// The stream's `ver`.
    pub version: u32,
    /// The fields every event starts with, in order, before its own payload.
    pub envelope: Vec<String>,
    /// Every event's name.
    pub names: Vec<String>,
}

/// The size a test without one has; `rules.json` ranks it last.
const UNSIZED: &str = "unsized";

/// `rules.json` as built in, for a process in another language that must
/// run by the same rules: the PHP runner reads this text.
pub const RULES_JSON: &str = include_str!("../rules.json");

static RULES: LazyLock<Rules> = LazyLock::new(|| {
    // The file is part of the crate and the tests read it, so a broken one
    // never ships: a failure here is a build that skipped its tests.
    let rules: Rules = serde_json::from_str(RULES_JSON).expect("rules.json does not parse");
    assert_eq!(
        VERSION, rules.version,
        "rules.json is not version {VERSION}"
    );
    rules
});

/// The rules.
pub fn rules() -> &'static Rules {
    &RULES
}

impl Rules {
    /// The outcome named `name`, or `None` for a word that is not one.
    pub fn outcome(&self, name: &str) -> Option<&Outcome> {
        self.outcomes.iter().find(|outcome| outcome.name == name)
    }

    /// The rank of `size` in the `size` order. A test with no size, or with
    /// one the rules do not know, ranks as unsized.
    pub fn size_rank(&self, size: Option<&str>) -> u32 {
        let rank = |name: &str| {
            self.sizes
                .iter()
                .find(|size| size.name == name)
                .map(|size| size.rank)
        };
        size.and_then(rank)
            .or_else(|| rank(UNSIZED))
            .expect("rules.json ranks unsized tests")
    }

    /// A test's defect score from its history, newest first: the sum of
    /// each kept outcome's severity times `decay` to the power of its age.
    /// Outcomes past the history limit do not count.
    pub fn defect_score<'a>(&self, outcomes: impl IntoIterator<Item = &'a Outcome>) -> f64 {
        let mut weight = 1.0;
        let mut score = 0.0;
        for outcome in outcomes.into_iter().take(self.history.limit) {
            score += weight * f64::from(outcome.severity);
            weight *= self.history.decay;
        }
        score
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outcome(name: &str) -> &'static Outcome {
        rules().outcome(name).expect(name)
    }

    #[test]
    fn the_rules_parse_at_their_version() {
        assert_eq!(VERSION, rules().version);
    }

    #[test]
    fn each_outcome_has_its_severity_and_defect_flag() {
        let table: Vec<(&str, u32, bool)> = rules()
            .outcomes
            .iter()
            .map(|outcome| (outcome.name.as_str(), outcome.severity, outcome.defect))
            .collect();
        assert_eq!(
            vec![
                ("pass", 0, false),
                ("cached", 0, false),
                ("fail", 5, true),
                ("error", 6, true),
                ("skip", 1, false),
                ("incomplete", 3, false),
                ("risky", 2, true),
            ],
            table
        );
    }

    #[test]
    fn names_are_unique() {
        let rules = rules();
        let unique = |names: Vec<&str>| {
            let mut sorted = names.clone();
            sorted.sort_unstable();
            sorted.dedup();
            sorted.len() == names.len()
        };
        assert!(unique(
            rules.outcomes.iter().map(|o| o.name.as_str()).collect()
        ));
        assert!(unique(rules.orders.iter().map(String::as_str).collect()));
        assert!(unique(
            rules.sizes.iter().map(|s| s.name.as_str()).collect()
        ));
        assert!(unique(
            rules.events.names.iter().map(String::as_str).collect()
        ));
        let mut codes: Vec<i32> = rules.exit.iter().map(|exit| exit.code).collect();
        codes.dedup();
        assert_eq!(rules.exit.len(), codes.len());
    }

    #[test]
    fn an_unknown_word_is_no_outcome() {
        assert_eq!(None, rules().outcome("passed"));
    }

    #[test]
    fn sizes_rank_smallest_first_and_unsized_last() {
        let rules = rules();
        assert_eq!(1, rules.size_rank(Some("small")));
        assert_eq!(2, rules.size_rank(Some("medium")));
        assert_eq!(3, rules.size_rank(Some("large")));
        assert_eq!(4, rules.size_rank(None));
        assert_eq!(4, rules.size_rank(Some("huge")));
    }

    #[test]
    fn each_older_run_counts_half() {
        // fail now, error before, pass before that: 5 + 6/2 + 0/4.
        let history = [outcome("fail"), outcome("error"), outcome("pass")];
        assert_eq!(8.0, rules().defect_score(history));
    }

    #[test]
    fn runs_past_the_history_limit_do_not_count() {
        let rules = rules();
        let kept = vec![outcome("skip"); rules.history.limit];
        let longer = vec![outcome("skip"); rules.history.limit + 4];
        assert_eq!(rules.defect_score(kept), rules.defect_score(longer));
    }

    #[test]
    fn the_envelope_comes_in_order() {
        assert_eq!(vec!["ver", "event", "ts", "seq"], rules().events.envelope);
    }

    #[test]
    fn exit_codes_are_zero_one_two() {
        let codes: Vec<i32> = rules().exit.iter().map(|exit| exit.code).collect();
        assert_eq!(vec![0, 1, 2], codes);
    }
}
