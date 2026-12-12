//! The run's history and its orders on the PHP side, the lib's
//! (`crucible_rules::history`, `crucible_rules::order`).
//!
//! Every run records each test's outcome, in the rules' words, and duration in
//! `.crucible.cache/results.json`, PHP Crucible's result cache. The files
//! run largest first, which keeps the workers even; `--order-by` takes the
//! lib's orders over the files instead: `reverse` and `random` (seeded by
//! `--random-order-seed`, else the clock, and said) over that order, and
//! `duration` and `defects` from the history of each file's tests, summed.
//! `size` reads a size each test declares, which PHP tests do not, so it is
//! refused. With more than one job the files start in this order and finish
//! as they do.

use std::path::Path;

use crucible_rules::history::History;
use crucible_rules::order::{Ordered, order};

use crate::cache;

/// The history's file under the cache.
pub const FILE: &str = "results.json";

/// The history the cache holds, or an empty one.
pub fn load(cache: &Path) -> History {
    History::load(&cache.join(FILE))
}

/// Writes the history beside its file and renames it over.
pub fn save(cache: &Path, history: &History) -> Result<(), String> {
    let text = history.text().map_err(|e| e.to_string())?;
    cache::replace(&cache.join(FILE), &text)
}

/// The order a command line asks for.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Asked {
    pub by: Option<String>,
    pub seed: Option<u64>,
}

impl Asked {
    /// Takes `flag`, with its `value`; `None` when the flag is not an order's.
    pub fn take(
        &mut self,
        flag: &str,
        value: impl FnOnce() -> Result<String, String>,
    ) -> Option<Result<(), String>> {
        let taken = match flag {
            "--order-by" => value().map(|by| self.by = Some(by)),
            "--random-order-seed" => value().and_then(|seed| {
                let seed = seed.parse().map_err(|_| {
                    format!("--random-order-seed takes a whole number, not {seed:?}")
                })?;
                self.seed = Some(seed);
                Ok(())
            }),
            _ => return None,
        };
        Some(taken)
    }

    /// Refuses what no run can do: an order the PHP side cannot read, a seed
    /// for an order that is not random.
    pub fn check(&self) -> Result<(), String> {
        if self.seed.is_some() && self.by.as_deref() != Some("random") {
            return Err("--random-order-seed needs --order-by random".to_owned());
        }
        if self.by.as_deref() == Some("size") {
            return Err(
                "--order-by size reads the size each test declares, and PHP tests declare none"
                    .to_owned(),
            );
        }
        Ok(())
    }
}

/// A file with what the orders read of it.
struct File {
    name: String,
    duration: f64,
    score: f64,
}

impl Ordered for File {
    fn size(&self) -> Option<&str> {
        None
    }
    fn duration(&self) -> f64 {
        self.duration
    }
    fn defect_score(&self) -> f64 {
        self.score
    }
}

/// `files`, in the order they run by default, in the order `by` names; the
/// seed is `random`'s.
pub fn arrange(
    files: Vec<String>,
    by: &str,
    seed: u64,
    history: &History,
) -> Result<Vec<String>, String> {
    let files = files
        .into_iter()
        .map(|name| {
            let prefix = format!("{name}::");
            let tests = history.tests.keys().filter(|id| id.starts_with(&prefix));
            let (mut duration, mut score) = (0.0, 0.0);
            for id in tests {
                duration += history.duration(id);
                score += history.defect_score(id, |word| word);
            }
            File {
                name,
                duration,
                score,
            }
        })
        .collect();
    Ok(order(files, by, seed)?
        .into_iter()
        .map(|file| file.name)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files() -> Vec<String> {
        ["a.crucible.md", "b.crucible.md", "c.crucible.md"]
            .map(String::from)
            .to_vec()
    }

    #[test]
    fn duration_and_defects_read_each_files_tests() {
        let mut history = History::default();
        history.record("a.crucible.md::it one", "pass", Some(3.0), false);
        history.record("b.crucible.md::it one", "pass", Some(0.5), false);
        history.record("b.crucible.md::it two", "pass", Some(0.25), false);
        history.record("c.crucible.md::it one", "fail", Some(1.0), false);

        assert_eq!(
            vec!["b.crucible.md", "c.crucible.md", "a.crucible.md"],
            arrange(files(), "duration", 0, &history).unwrap()
        );
        assert_eq!(
            vec!["c.crucible.md", "b.crucible.md", "a.crucible.md"],
            arrange(files(), "defects", 0, &history).unwrap()
        );
        assert_eq!(
            vec!["c.crucible.md", "b.crucible.md", "a.crucible.md"],
            arrange(files(), "reverse", 0, &history).unwrap()
        );
        assert_eq!(files(), arrange(files(), "default", 0, &history).unwrap());
    }

    #[test]
    fn random_replays_its_seed() {
        let history = History::default();
        let many: Vec<String> = (0..20).map(|n| format!("{n}.crucible.md")).collect();
        let first = arrange(many.clone(), "random", 7, &history).unwrap();
        assert_eq!(first, arrange(many.clone(), "random", 7, &history).unwrap());
        assert_ne!(many, first);
    }

    #[test]
    fn what_cannot_run_is_refused() {
        let mut asked = Asked::default();
        assert_eq!(
            Some(Ok(())),
            asked.take("--random-order-seed", || Ok("9".into()))
        );
        assert_eq!(
            Err("--random-order-seed needs --order-by random".to_owned()),
            asked.check()
        );
        assert_eq!(
            Some(Ok(())),
            asked.take("--order-by", || Ok("random".into()))
        );
        assert_eq!(Ok(()), asked.check());

        let size = Asked {
            by: Some("size".into()),
            seed: None,
        };
        assert!(size.check().unwrap_err().contains("PHP tests declare none"));
        assert!(
            arrange(files(), "fastest", 0, &History::default())
                .unwrap_err()
                .starts_with("no order \"fastest\"")
        );
        assert!(
            Asked::default()
                .take("--random-order-seed", || Ok("x".into()))
                .unwrap()
                .is_err()
        );
    }

    #[test]
    fn the_history_is_saved_and_read_back() {
        let dir = std::env::temp_dir().join(format!("crucible-order-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut history = History::default();
        history.record("a.crucible.md::it one", "fail", Some(1.0), false);
        save(&dir, &history).unwrap();
        assert_eq!(history.tests, load(&dir).tests);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
