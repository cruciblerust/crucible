//! Paths as PHP and the user read them.
//!
//! `canonicalize` on Windows gives a verbatim path, `\\?\C:\a\b`, which PHP
//! cannot open files through once a `/` is joined to it: the runner said
//! `cannot read \\?\C:\...\root/tests/A.crucible.md`. Every path the PHP side
//! canonicalizes goes through `canonical`, which drops the prefix, so the root,
//! git's top folder and a changed file compare as one kind of path.

use std::io;
use std::path::{Path, PathBuf};

pub(crate) fn sorted_entries(dir: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .collect();
    paths.sort();
    paths
}

/// `path` made absolute with every link resolved, without Windows' verbatim prefix.
pub fn canonical(path: &Path) -> io::Result<PathBuf> {
    let resolved = path.canonicalize()?;
    if cfg!(windows)
        && let Some(plain) = without_verbatim(&resolved.to_string_lossy())
    {
        return Ok(PathBuf::from(plain));
    }
    Ok(resolved)
}

/// A relative path as the run names it, to PHP and in its messages: `/`
/// between folders on every system, never Windows' `\\`, which PHP and JSON
/// would read as an escape (`resources\\unique.txt`).
pub fn slashed(path: &Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        text.replace('\\', "/")
    } else {
        text.into_owned()
    }
}

/// The path a verbatim one names: `\\?\C:\a` is `C:\a`, `\\?\UNC\host\share`
/// is `\\host\share`. `None` when `text` is not verbatim, or is a verbatim
/// form with no plain spelling (a device or volume path), kept as it is.
pub fn without_verbatim(text: &str) -> Option<String> {
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return Some(format!(r"\\{rest}"));
    }
    let rest = text.strip_prefix(r"\\?\")?;
    let mut chars = rest.chars();
    let drive = chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.next() == Some(':');
    drive.then(|| rest.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_verbatim_path_is_spelled_plain() {
        assert_eq!(
            Some(r"C:\Users\runner\AppData\Local\Temp\root".to_owned()),
            without_verbatim(r"\\?\C:\Users\runner\AppData\Local\Temp\root")
        );
        assert_eq!(
            Some(r"\\host\share\root".to_owned()),
            without_verbatim(r"\\?\UNC\host\share\root")
        );
        assert_eq!(None, without_verbatim(r"C:\already\plain"));
        assert_eq!(None, without_verbatim("/home/me/root"));
        assert_eq!(None, without_verbatim(r"\\?\Volume{0b1c}\root"));
    }

    #[test]
    fn a_relative_path_is_slashed() {
        assert_eq!(
            "resources/css/app.css",
            slashed(Path::new("resources/css/app.css"))
        );
        #[cfg(windows)]
        assert_eq!(
            "resources/unique.txt",
            slashed(Path::new(r"resources\unique.txt"))
        );
    }

    #[test]
    fn a_canonical_path_is_absolute_and_resolved() {
        let here = canonical(Path::new(".")).unwrap();
        assert!(here.is_absolute());
        assert!(!here.to_string_lossy().starts_with(r"\\?\"));
    }
}
