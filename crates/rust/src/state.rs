use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};

const LAST_FAILED: &str = "target/crucible/last-failed.json";

#[derive(Debug, Serialize, Deserialize)]
struct LastFailed {
    packages: Vec<String>,
}

fn last_failed_path(root: &Path) -> PathBuf {
    root.join(LAST_FAILED)
}

/// Packages recorded by the last non-zero run, or none when there is no state.
pub fn last_failed_packages(root: &Path) -> Vec<String> {
    let Ok(text) = fs::read_to_string(last_failed_path(root)) else {
        return Vec::new();
    };

    serde_json::from_str::<LastFailed>(&text)
        .map(|state| state.packages)
        .unwrap_or_default()
}

/// Remember the packages of a failed run. An empty list means the whole
/// workspace was selected, which `--last-failed` also runs.
pub fn record_last_failed(root: &Path, packages: &[String]) -> Result<()> {
    let path = last_failed_path(root);

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let text = serde_json::to_string_pretty(&LastFailed {
        packages: packages.to_vec(),
    })?;
    fs::write(path, text)?;

    Ok(())
}

/// A passing run clears the previous failure, so the next `--last-failed`
/// falls back to the whole workspace instead of rerunning an old set.
pub fn clear_last_failed(root: &Path) -> Result<()> {
    match fs::remove_file(last_failed_path(root)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;

    use super::*;

    #[test]
    fn last_failed_round_trips_and_clears() {
        let directory = tempdir().expect("tempdir");
        let root = directory.path();

        assert!(last_failed_packages(root).is_empty());

        record_last_failed(root, &["cart".to_string(), "checkout".to_string()]).expect("record");
        assert_eq!(
            vec!["cart".to_string(), "checkout".to_string()],
            last_failed_packages(root)
        );

        clear_last_failed(root).expect("clear");
        assert!(last_failed_packages(root).is_empty());
        clear_last_failed(root).expect("clear is idempotent");
    }
}
