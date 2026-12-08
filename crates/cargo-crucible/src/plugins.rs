//! Report formats, subscribers and progress views as process plugins (D-050):
//! a program in any language, configured as a check is, fed the run's JSON.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};

use anyhow::{Context, Result, bail};
use serde::Deserialize;

/// What a plugin is fed and where its output goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// The live event stream on standard input.
    Subscriber,
    /// The finished report's JSON on standard input; writes `{output}`.
    ReportFormat,
    /// The live event stream; its standard output replaces the progress.
    ProgressView,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Kind::Subscriber => "subscriber",
            Kind::ReportFormat => "report-format",
            Kind::ProgressView => "progress-view",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        [Kind::Subscriber, Kind::ReportFormat, Kind::ProgressView]
            .into_iter()
            .find(|kind| kind.word() == value)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plugin {
    pub name: String,
    pub kind: Kind,
    pub argv: Vec<String>,
    pub description: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Spec {
    kind: String,
    argv: Vec<String>,
    #[serde(default)]
    description: Option<String>,
}

/// The configured plugins: the workspace's table, then the root package's,
/// whose entry replaces the workspace's of the same name.
pub fn load(root: &Path) -> Result<BTreeMap<String, Plugin>> {
    let metadata = cargo_metadata::MetadataCommand::new()
        .current_dir(root)
        .no_deps()
        .exec()?;
    let mut plugins = configured(&metadata.workspace_metadata)?;
    if let Some(package) = metadata.root_package() {
        plugins.extend(configured(&package.metadata)?);
    }
    Ok(plugins)
}

/// The plugin of `kind` named `name`, if one is configured.
pub fn named<'a>(
    plugins: &'a BTreeMap<String, Plugin>,
    kind: Kind,
    name: &str,
) -> Option<&'a Plugin> {
    plugins.get(name).filter(|plugin| plugin.kind == kind)
}

/// The plugins one metadata table configures, `metadata.crucible.plugins`.
pub fn configured(metadata: &serde_json::Value) -> Result<BTreeMap<String, Plugin>> {
    let mut plugins = BTreeMap::new();
    for (name, spec) in crate::runners::specs::<Spec>(metadata, "plugins", "plugin")? {
        let name = &name;
        let Some(kind) = Kind::parse(&spec.kind) else {
            bail!(
                "the plugin `{name}` has an unknown kind `{}`; supported: subscriber, report-format, progress-view",
                spec.kind
            );
        };
        if spec.argv.is_empty() {
            bail!("the plugin `{name}` has an empty argv");
        }
        plugins.insert(
            name.clone(),
            Plugin {
                name: name.clone(),
                kind,
                argv: spec.argv,
                description: spec.description,
            },
        );
    }
    Ok(plugins)
}

/// Whether `program` can be run from `root`: a path with a separator is
/// looked up from the root, a bare name on `path`.
pub fn found(program: &str, root: &Path, path: Option<&std::ffi::OsStr>) -> bool {
    let program = Path::new(program);
    if program.components().count() > 1 || program.is_absolute() {
        return root.join(program).is_file();
    }
    path.map(std::env::split_paths)
        .into_iter()
        .flatten()
        .any(|directory| directory.join(program).is_file())
}

/// The argv with `{output}` filled.
pub fn argv(plugin: &Plugin, output: Option<&Path>) -> Vec<String> {
    let output = output.map(|output| output.to_string_lossy().into_owned());
    plugin
        .argv
        .iter()
        .map(|arg| match &output {
            Some(output) => arg.replace("{output}", output),
            None => arg.clone(),
        })
        .collect()
}

/// Run a report-format plugin: the report's JSON on its standard input.
pub fn report(plugin: &Plugin, root: &Path, json: &str, output: &Path) -> Result<()> {
    if let Some(parent) = output.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("could not create {}", parent.display()))?;
    }
    let argv = argv(plugin, Some(output));
    let mut child = Command::new(&argv[0])
        .args(&argv[1..])
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("could not start the report format `{}`", plugin.name))?;
    if let Some(mut stdin) = child.stdin.take() {
        // A program that reads none of it closes the pipe: not an error itself.
        let _ = stdin.write_all(json.as_bytes());
    }
    let finished = child
        .wait_with_output()
        .with_context(|| format!("the report format `{}` did not finish", plugin.name))?;
    if !finished.status.success() {
        bail!(
            "the report format `{}` failed ({}): {}",
            plugin.name,
            finished.status,
            String::from_utf8_lossy(&finished.stderr).trim()
        );
    }
    Ok(())
}

/// A running subscriber or progress view: the event stream is written to its
/// standard input, and dropping it closes that and waits for the program.
pub struct Sink {
    stdin: Option<ChildStdin>,
    child: Child,
}

impl Sink {
    /// Start the plugin. A progress view's standard output is Crucible's; a
    /// subscriber's is discarded, so it cannot mix into the report.
    pub fn spawn(plugin: &Plugin, root: &Path) -> Result<Self> {
        let argv = argv(plugin, None);
        let mut child = Command::new(&argv[0])
            .args(&argv[1..])
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(if plugin.kind == Kind::ProgressView {
                Stdio::inherit()
            } else {
                Stdio::null()
            })
            .spawn()
            .with_context(|| {
                format!(
                    "could not start the {} `{}`",
                    plugin.kind.word(),
                    plugin.name
                )
            })?;
        Ok(Self {
            stdin: child.stdin.take(),
            child,
        })
    }
}

impl Write for Sink {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        match &mut self.stdin {
            Some(stdin) => stdin.write(bytes),
            None => Ok(bytes.len()),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match &mut self.stdin {
            Some(stdin) => stdin.flush(),
            None => Ok(()),
        }
    }
}

impl Drop for Sink {
    fn drop(&mut self) {
        drop(self.stdin.take());
        let _ = self.child.wait();
    }
}

/// One row of `cargo crucible extensions`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub kind: &'static str,
    pub key: String,
    pub description: String,
    /// The program it runs; `None` for Crucible's own.
    pub program: Option<String>,
    pub available: bool,
}

/// The listing as PHP's table: KIND, KEY, DESCRIPTION, AVAILABLE, REQUIREMENTS.
pub fn table(entries: &[Entry]) -> String {
    let mut rows = vec![[
        "KIND".to_string(),
        "KEY".to_string(),
        "DESCRIPTION".to_string(),
        "AVAILABLE".to_string(),
        "REQUIREMENTS".to_string(),
    ]];
    for entry in entries {
        rows.push([
            entry.kind.to_string(),
            entry.key.clone(),
            entry.description.clone(),
            if entry.available { "yes" } else { "no" }.to_string(),
            requirement(entry),
        ]);
    }
    let widths: Vec<usize> = (0..5)
        .map(|column| {
            rows.iter()
                .map(|row| row[column].chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    let mut text = String::new();
    for row in rows {
        let mut line = String::new();
        for (column, cell) in row.iter().enumerate() {
            if column > 0 {
                line.push_str("  ");
            }
            line.push_str(cell);
            if column < 4 {
                line.push_str(&" ".repeat(widths[column] - cell.chars().count()));
            }
        }
        text.push_str(line.trim_end());
        text.push('\n');
    }
    text
}

/// One entry, for `--key`.
pub fn detail(entry: &Entry) -> String {
    let description = if entry.description.is_empty() {
        entry.kind
    } else {
        entry.description.as_str()
    };
    let available = if entry.available {
        "yes".to_string()
    } else {
        format!("no ({})", requirement(entry))
    };
    format!("{}\n  {description}\n\nAvailable: {available}\n", entry.key)
}

/// The listing as JSON.
pub fn json(entries: &[Entry]) -> String {
    let listed: Vec<serde_json::Value> = entries
        .iter()
        .map(|entry| {
            serde_json::json!({
                "kind": entry.kind,
                "key": entry.key,
                "description": entry.description,
                "program": entry.program,
                "available": entry.available,
            })
        })
        .collect();
    let mut text = serde_json::to_string_pretty(&listed).unwrap_or_default();
    text.push('\n');
    text
}

fn requirement(entry: &Entry) -> String {
    match &entry.program {
        None => "-".to_string(),
        Some(program) if entry.available => program.clone(),
        Some(program) => format!("missing: {program}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plugin(kind: Kind, argv: &[&str]) -> Plugin {
        Plugin {
            name: "p".to_string(),
            kind,
            argv: argv.iter().map(|arg| arg.to_string()).collect(),
            description: None,
        }
    }

    #[test]
    fn a_plugin_table_gives_each_its_kind_and_argv() {
        let metadata = serde_json::json!({ "crucible": { "plugins": {
            "html": { "kind": "report-format", "argv": ["python3", "html.py", "{output}"], "description": "An HTML page" },
            "tap": { "kind": "subscriber", "argv": ["./tap.sh"] },
            "dots": { "kind": "progress-view", "argv": ["dots"] },
        }}});

        let plugins = configured(&metadata).expect("configured");

        assert_eq!(3, plugins.len());
        assert_eq!(Kind::ReportFormat, plugins["html"].kind);
        assert_eq!(
            Some("An HTML page".to_string()),
            plugins["html"].description
        );
        assert_eq!(Kind::Subscriber, plugins["tap"].kind);
        assert_eq!(vec!["dots".to_string()], plugins["dots"].argv);
        assert!(configured(&serde_json::json!({})).expect("none").is_empty());
    }

    #[test]
    fn an_unknown_kind_an_empty_argv_or_an_unknown_key_is_refused() {
        for spec in [
            serde_json::json!({ "kind": "reporter", "argv": ["x"] }),
            serde_json::json!({ "kind": "subscriber", "argv": [] }),
            serde_json::json!({ "kind": "subscriber", "argv": ["x"], "format": "json" }),
        ] {
            let metadata = serde_json::json!({ "crucible": { "plugins": { "p": spec } } });
            assert!(configured(&metadata).is_err(), "{spec}");
        }
    }

    #[test]
    fn a_program_is_found_on_the_path_or_from_the_root() {
        let root = std::env::temp_dir().join(format!("crucible-plugins-{}", std::process::id()));
        std::fs::create_dir_all(root.join("bin")).expect("bin");
        std::fs::write(root.join("bin/tool"), "").expect("tool");
        let path = std::env::join_paths([root.join("bin")]).expect("path");

        assert!(found("tool", Path::new("/"), Some(&path)));
        assert!(found("bin/tool", &root, None));
        assert!(found("./bin/tool", &root, None));
        assert!(!found("missing", &root, Some(&path)));
        assert!(!found("bin/missing", &root, None));
        std::fs::remove_dir_all(&root).expect("clean");
    }

    #[test]
    fn the_output_fills_its_placeholder() {
        let plugin = plugin(Kind::ReportFormat, &["gen", "--out={output}", "{output}"]);

        assert_eq!(
            vec!["gen", "--out=target/r.html", "target/r.html"],
            argv(&plugin, Some(Path::new("target/r.html")))
        );
    }

    #[test]
    fn a_report_format_reads_the_json_and_writes_its_file() {
        let root = std::env::temp_dir().join(format!("crucible-report-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("root");
        let output = root.join("out.txt");
        let copy = plugin(
            Kind::ReportFormat,
            &["sh", "-c", "cat > \"$0\"", "{output}"],
        );
        report(&copy, &root, "{\"status\":\"passed\"}", &output).expect("report");
        assert_eq!(
            "{\"status\":\"passed\"}",
            std::fs::read_to_string(&output).expect("read")
        );

        let failing = plugin(Kind::ReportFormat, &["sh", "-c", "echo broken >&2; exit 3"]);
        let error = report(&failing, &root, "{}", &output).expect_err("fails");
        assert!(format!("{error:#}").contains("broken"), "{error:#}");
        std::fs::remove_dir_all(&root).expect("clean");
    }

    #[test]
    fn a_sink_feeds_the_program_and_waits_for_it() {
        let root = std::env::temp_dir().join(format!("crucible-sink-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("root");
        let tee = plugin(Kind::Subscriber, &["sh", "-c", "cat > events.ndjson"]);
        {
            let mut sink = Sink::spawn(&tee, &root).expect("spawn");
            sink.write_all(b"{\"event\":\"run:start\"}\n")
                .expect("write");
        }
        assert_eq!(
            "{\"event\":\"run:start\"}\n",
            std::fs::read_to_string(root.join("events.ndjson")).expect("read")
        );
        std::fs::remove_dir_all(&root).expect("clean");
    }

    fn entries() -> Vec<Entry> {
        vec![
            Entry {
                kind: "report-format",
                key: "junit".to_string(),
                description: "JUnit XML".to_string(),
                program: None,
                available: true,
            },
            Entry {
                kind: "subscriber",
                key: "tap".to_string(),
                description: String::new(),
                program: Some("tap-writer".to_string()),
                available: false,
            },
        ]
    }

    #[test]
    fn the_listing_is_phps_table() {
        assert_eq!(
            "\
KIND           KEY    DESCRIPTION  AVAILABLE  REQUIREMENTS
report-format  junit  JUnit XML    yes        -
subscriber     tap                 no         missing: tap-writer
",
            table(&entries())
        );
    }

    #[test]
    fn one_entry_shows_its_detail_and_the_listing_has_json() {
        assert_eq!(
            "tap\n  subscriber\n\nAvailable: no (missing: tap-writer)\n",
            detail(&entries()[1])
        );
        let listed: serde_json::Value = serde_json::from_str(&json(&entries())).expect("json");
        assert_eq!("subscriber", listed[1]["kind"]);
        assert_eq!(false, listed[1]["available"]);
        assert_eq!("tap-writer", listed[1]["program"]);
        assert!(listed[0]["program"].is_null());
    }
}
