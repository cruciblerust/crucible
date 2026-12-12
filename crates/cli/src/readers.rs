//! The lib's readers on the PHP side (`crucible-report`): TeamCity on stdout,
//! the testdox documentation and the Open Test Reporting log, fed each test as
//! it finishes, with the outcome word the rules give it.

use std::fs::{self, File};
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crucible_report::{Otr, Output, Reader, TeamCity, TestDox, TestDoxTargets};

/// The readers a command line asks for.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Asked {
    pub teamcity: bool,
    pub testdox: bool,
    pub testdox_text: Option<PathBuf>,
    pub testdox_html: Option<PathBuf>,
    pub testdox_summary: Option<PathBuf>,
    pub otr: Option<PathBuf>,
}

impl Asked {
    /// Takes `flag`, with `value` for one that names a file; `None` when the
    /// flag is not a reader's.
    pub fn take(
        &mut self,
        flag: &str,
        value: impl FnOnce() -> Result<String, String>,
    ) -> Option<Result<(), String>> {
        let file = match flag {
            "--teamcity" => {
                self.teamcity = true;
                return Some(Ok(()));
            }
            "--testdox" => {
                self.testdox = true;
                return Some(Ok(()));
            }
            "--testdox-text" => &mut self.testdox_text,
            "--testdox-html" => &mut self.testdox_html,
            "--testdox-summary" => &mut self.testdox_summary,
            "--log-otr" => &mut self.otr,
            _ => return None,
        };
        Some(value().map(|path| *file = Some(PathBuf::from(path))))
    }
}

/// The readers of a run, each writing where the command line said.
pub struct Readers(Vec<Box<dyn Reader>>);

impl Readers {
    /// Opens what `asked` names, a path from `root`.
    pub fn open(asked: &Asked, root: &Path) -> Result<Self, String> {
        let create = |path: &PathBuf| -> Result<Output, String> {
            let path = root.join(path);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
            }
            File::create(&path)
                .map(|file| Box::new(BufWriter::new(file)) as Output)
                .map_err(|e| format!("{}: {e}", path.display()))
        };
        let mut readers: Vec<Box<dyn Reader>> = Vec::new();
        if asked.teamcity {
            readers.push(Box::new(TeamCity::new(
                Box::new(std::io::stdout()),
                std::process::id().to_string(),
                Default::default(),
                None,
            )));
        }
        let mut targets = TestDoxTargets::default();
        if asked.testdox {
            targets.text = Some(Box::new(std::io::stdout()));
        }
        if let Some(path) = &asked.testdox_text {
            targets.text = Some(create(path)?);
        }
        if let Some(path) = &asked.testdox_html {
            targets.html = Some(create(path)?);
        }
        if let Some(path) = &asked.testdox_summary {
            targets.summary = Some(create(path)?);
        }
        if targets.text.is_some() || targets.html.is_some() || targets.summary.is_some() {
            readers.push(Box::new(TestDox::new(targets)));
        }
        if let Some(path) = &asked.otr {
            readers.push(Box::new(Otr::new(
                create(path)?,
                crucible_report::host_name(),
                crucible_report::system().to_string(),
            )));
        }
        Ok(Self(readers))
    }

    pub fn start(&mut self) {
        let now = SystemTime::now();
        for reader in &mut self.0 {
            reader.start(now, env!("CARGO_PKG_VERSION"));
        }
    }

    /// A test finished: its id and the rules' word for its outcome.
    pub fn test(&mut self, id: &str, outcome: &str) {
        let now = SystemTime::now();
        for reader in &mut self.0 {
            reader.test(now, id, outcome);
        }
    }

    pub fn finish(&mut self, seconds: f64) {
        let now = SystemTime::now();
        for reader in &mut self.0 {
            reader.finish(now, seconds);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_reader_flag_is_taken_and_a_file_needs_its_value() {
        let mut asked = Asked::default();
        for (flag, value) in [
            ("--teamcity", ""),
            ("--testdox", ""),
            ("--testdox-text", "dox.txt"),
            ("--testdox-html", "dox.html"),
            ("--testdox-summary", "summary.txt"),
            ("--log-otr", "otr.xml"),
        ] {
            let taken = asked.take(flag, || Ok(value.to_owned()));
            assert_eq!(Some(Ok(())), taken, "{flag}");
        }
        assert_eq!(
            Asked {
                teamcity: true,
                testdox: true,
                testdox_text: Some("dox.txt".into()),
                testdox_html: Some("dox.html".into()),
                testdox_summary: Some("summary.txt".into()),
                otr: Some("otr.xml".into()),
            },
            asked
        );
        assert_eq!(None, asked.take("--jobs", || Ok("2".to_owned())));
        assert_eq!(
            Some(Err("no value".to_owned())),
            asked.take("--log-otr", || Err("no value".to_owned()))
        );
    }
}
