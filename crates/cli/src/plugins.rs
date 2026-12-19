//! The lib's process plugins on the PHP side (`crucible_report::plugins`),
//! declared in the root `crucible.toml` under `plugins`: `--subscriber NAME`
//! feeds a subscriber the run's event stream, `--view NAME` a progress view,
//! whose standard output is the run's while it runs, and `--report NAME=PATH`
//! hands a report-format plugin the run report's JSON (`run_report`).

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::Path;

use crucible_report::plugins::{Kind, Plugin, Sink, named};

/// The plugins a command line asks for, by name.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Asked {
    pub subscribers: Vec<String>,
    pub view: Option<String>,
}

impl Asked {
    /// Takes `flag`, with its `value`; `None` when the flag is not a plugin's.
    pub fn take(
        &mut self,
        flag: &str,
        value: impl FnOnce() -> Result<String, String>,
    ) -> Option<Result<(), String>> {
        let taken = match flag {
            "--subscriber" => value().map(|name| self.subscribers.push(name)),
            "--view" => value().map(|name| self.view = Some(name)),
            _ => return None,
        };
        Some(taken)
    }
}

/// The views crucible draws itself (`crucible_ui`), named as the Rust
/// side names its own: `auto` and `map` the map inline, `map-fullscreen` on
/// the alternate screen; `plain`, `console` and `console-fullscreen` the
/// report alone.
pub const BUILT_IN_VIEWS: &[&str] = &[
    "auto",
    "map",
    "map-fullscreen",
    "plain",
    "console",
    "console-fullscreen",
];

/// The plugin of `kind` named `name` among the declared ones, or why not.
pub fn find<'a>(
    plugins: &'a BTreeMap<String, Plugin>,
    kind: Kind,
    name: &str,
) -> Result<&'a Plugin, String> {
    named(plugins, kind, name).ok_or_else(|| {
        let of_kind: Vec<&str> = plugins
            .values()
            .filter(|plugin| plugin.kind == kind)
            .map(|plugin| plugin.name.as_str())
            .collect();
        let known = if of_kind.is_empty() {
            "none is".to_owned()
        } else {
            format!("{} are", of_kind.join(", "))
        };
        format!(
            "no {} `{name}`: crucible.toml declares plugins under `plugins`, and {known}",
            kind.word()
        )
    })
}

/// The running subscribers and progress view the command line names.
/// `replaced` is what a progress view cannot stand beside: stdout a report's,
/// or TeamCity or testdox on it.
pub fn start(
    asked: &Asked,
    plugins: &BTreeMap<String, Plugin>,
    root: &Path,
    replaced: Option<&str>,
) -> Result<Vec<Box<dyn Write>>, String> {
    let mut sinks: Vec<Box<dyn Write>> = Vec::new();
    let mut spawn = |plugin: &Plugin| -> Result<(), String> {
        sinks.push(Box::new(
            Sink::spawn(plugin, root).map_err(|e| format!("{e:#}"))?,
        ));
        Ok(())
    };
    for name in &asked.subscribers {
        spawn(find(plugins, Kind::Subscriber, name)?)?;
    }
    if let Some(name) = asked
        .view
        .as_ref()
        .filter(|name| !BUILT_IN_VIEWS.contains(&name.as_str()))
    {
        let plugin = find(plugins, Kind::ProgressView, name)?;
        if let Some(replaced) = replaced {
            return Err(format!(
                "the progress view `{name}` writes on stdout while the run goes; leave out {replaced}"
            ));
        }
        spawn(plugin)?;
    }
    Ok(sinks)
}

/// One stream written to every target: the `--events` file and each plugin.
pub struct Tee(pub Vec<Box<dyn Write>>);

impl Write for Tee {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        for target in &mut self.0 {
            target.write_all(bytes)?;
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        for target in &mut self.0 {
            target.flush()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plugin(name: &str, kind: Kind) -> (String, Plugin) {
        (
            name.to_owned(),
            Plugin {
                name: name.to_owned(),
                kind,
                argv: vec!["true".to_owned()],
                description: None,
            },
        )
    }

    #[test]
    fn a_plugin_is_found_by_its_name_and_kind() {
        let plugins = BTreeMap::from([
            plugin("tap", Kind::Subscriber),
            plugin("html", Kind::ReportFormat),
        ]);
        assert_eq!("tap", find(&plugins, Kind::Subscriber, "tap").unwrap().name);
        assert_eq!(
            "no subscriber `html`: crucible.toml declares plugins under `plugins`, and tap are",
            find(&plugins, Kind::Subscriber, "html").unwrap_err()
        );
        assert_eq!(
            "no progress-view `dots`: crucible.toml declares plugins under `plugins`, and none is",
            find(&plugins, Kind::ProgressView, "dots").unwrap_err()
        );
    }

    #[test]
    fn a_progress_view_cannot_share_stdout() {
        let plugins = BTreeMap::from([plugin("dots", Kind::ProgressView)]);
        let asked = Asked {
            subscribers: Vec::new(),
            view: Some("dots".to_owned()),
        };
        let refused = start(&asked, &plugins, Path::new("."), Some("--format"))
            .err()
            .unwrap();
        assert_eq!(
            "the progress view `dots` writes on stdout while the run goes; leave out --format",
            refused
        );
    }

    #[test]
    fn the_tee_writes_every_target() {
        let mut tee = Tee(vec![Box::new(Vec::new()), Box::new(Vec::new())]);
        tee.write_all(b"line\n").unwrap();
        tee.flush().unwrap();
        assert_eq!(2, tee.0.len());
    }
}
