//! Resuming an interrupted mutation run (D-052).

use std::path::Path;

use crate::coverage_xml::sha1;
use crate::watch::content_digest;

/// The digest of the inputs the last run saw.
const FINGERPRINT: &str = "mutants-fingerprint";
/// The outcomes of the run before this one, for the mutants `--iterate` skips.
const PREVIOUS: &str = "mutants-previous.json";

/// Whether this run resumes the last: the Rust and Cargo files, and the
/// `--changed` diff, are unchanged, and the last run left outcomes. Those
/// outcomes are copied before cargo-mutants replaces them.
pub fn prepare(root: &Path, cache: &Path, diff: Option<&Path>) -> bool {
    let current = fingerprint(root, diff);
    let stored = std::fs::read_to_string(cache.join(FINGERPRINT)).ok();
    let outcomes = root.join("mutants.out/outcomes.json");
    let previous = cache.join(PREVIOUS);
    let resume = current.is_some()
        && stored.as_deref() == current.as_deref()
        && outcomes.is_file()
        && std::fs::copy(&outcomes, &previous).is_ok();

    if !resume {
        let _ = std::fs::remove_file(&previous);
    }

    match current {
        Some(current) => {
            let path = cache.join(FINGERPRINT);
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(path, current);
        }
        None => {
            let _ = std::fs::remove_file(cache.join(FINGERPRINT));
        }
    }

    resume
}

/// The outcomes `prepare` copied, when it resumed a run.
pub fn previous(cache: &Path) -> Option<String> {
    std::fs::read_to_string(cache.join(PREVIOUS)).ok()
}

fn fingerprint(root: &Path, diff: Option<&Path>) -> Option<String> {
    let mut digest = content_digest(root).ok()?;
    if let Some(diff) = diff {
        digest.push_str(&sha1(&std::fs::read(root.join(diff)).ok()?));
    }
    Some(digest)
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;

    use super::*;

    fn outcomes(root: &Path, text: &str) {
        std::fs::create_dir_all(root.join("mutants.out")).expect("mutants.out");
        std::fs::write(root.join("mutants.out/outcomes.json"), text).expect("outcomes");
    }

    #[test]
    fn a_run_resumes_only_when_its_inputs_and_outcomes_are_unchanged() {
        let directory = tempdir().expect("tempdir");
        let root = directory.path();
        let cache = root.join("target/crucible");
        crate::fixtures::files(root, &[("src/lib.rs", "pub fn one() {}\n")]);

        assert!(!prepare(root, &cache, None), "nothing to resume");
        assert!(!prepare(root, &cache, None), "no outcomes yet");

        outcomes(root, "{}");
        assert!(prepare(root, &cache, None), "same inputs and outcomes");
        assert_eq!(Some("{}".to_string()), previous(&cache));

        std::fs::write(root.join("src/lib.rs"), "pub fn two() {}\n").expect("change");
        assert!(!prepare(root, &cache, None), "a source changed");
        assert_eq!(None, previous(&cache));

        outcomes(root, "{}");
        assert!(prepare(root, &cache, None), "unchanged again");

        std::fs::create_dir_all(&cache).expect("target");
        let diff = cache.join("changed.diff");
        std::fs::write(&diff, "one diff").expect("diff");
        assert!(!prepare(root, &cache, Some(&diff)), "the diff changed");
        outcomes(root, "{}");
        assert!(prepare(root, &cache, Some(&diff)), "the same diff again");
        std::fs::write(&diff, "another diff").expect("diff");
        assert!(
            !prepare(root, &cache, Some(&diff)),
            "the diff changed again"
        );
    }
}
