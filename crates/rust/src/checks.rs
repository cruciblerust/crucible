use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, bail};
use cargo_metadata::MetadataCommand;
use serde::Deserialize;

use crate::report::Finding;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckFormat {
    /// The command's exit status is the whole contract.
    Exit,
    /// A `cargo cpd --format json` document.
    CpdJson,
    /// A small Crucible findings document.
    CrucibleJson,
}

impl CheckFormat {
    fn parse(value: &str) -> Result<Self> {
        match value {
            "exit" => Ok(Self::Exit),
            "cpd-json" => Ok(Self::CpdJson),
            "crucible-json" => Ok(Self::CrucibleJson),
            other => {
                bail!("unknown check format `{other}`; supported: exit, cpd-json, crucible-json")
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalCheck {
    pub name: String,
    pub argv: Vec<String>,
    pub format: CheckFormat,
    pub changed: bool,
    /// Seconds before the check is stopped; `None` means no limit.
    pub timeout: Option<u64>,
    /// A directory relative to the root to run in; `None` runs in the root.
    pub working_dir: Option<PathBuf>,
}

#[derive(Debug, Deserialize)]
struct CheckSpec {
    argv: Vec<String>,
    #[serde(default)]
    format: Option<String>,
    #[serde(default)]
    changed: bool,
    #[serde(default)]
    timeout: Option<u64>,
    #[serde(default)]
    working_dir: Option<String>,
}

/// Checks configured by the project: `crucible.toml` when present, else
/// Cargo metadata; `--no-config` leaves none.
pub fn load_with(root: &Path, config: &crate::config::Config) -> Result<Vec<ExternalCheck>> {
    if config.no_config() {
        return Ok(Vec::new());
    }

    if let Some(table) = config.metadata_table() {
        let mut checks = BTreeMap::new();
        collect(root, &table, &mut checks, "crucible.toml")?;
        return Ok(checks.into_values().collect());
    }

    load(root)
}

/// Checks configured in Cargo metadata. Workspace metadata first, then the
/// root package's; a package entry with the same name replaces the workspace one.
pub fn load(root: &Path) -> Result<Vec<ExternalCheck>> {
    let metadata = MetadataCommand::new()
        .current_dir(root.to_path_buf())
        .no_deps()
        .exec()?;

    let mut checks = BTreeMap::new();
    collect(root, &metadata.workspace_metadata, &mut checks, "workspace")?;

    if let Some(package) = metadata.root_package() {
        collect(root, &package.metadata, &mut checks, "package")?;
    }

    Ok(checks.into_values().collect())
}

fn collect(
    root: &Path,
    metadata: &serde_json::Value,
    checks: &mut BTreeMap<String, ExternalCheck>,
    scope: &str,
) -> Result<()> {
    let Some(crucible) = metadata.get("crucible") else {
        return Ok(());
    };
    let Some(configured) = crucible.get("checks") else {
        return Ok(());
    };
    let Some(configured) = configured.as_object() else {
        bail!("`[{scope}.metadata.crucible.checks]` must be a table");
    };

    for (name, value) in configured {
        if name.trim().is_empty() {
            bail!("a configured check has an empty name");
        }

        // The PHP side keeps its checks in the same general `checks` table;
        // entries that name a PHP tool (`command`, `phpstan`, `phpcpd`) are
        // read by its loader, not this one.
        if value.as_object().is_some_and(|fields| {
            fields.contains_key("command")
                || fields.contains_key("phpstan")
                || fields.contains_key("phpcpd")
        }) {
            continue;
        }

        let spec: CheckSpec = serde_json::from_value(value.clone())
            .with_context(|| format!("invalid configured check `{name}`"))?;

        if spec.argv.is_empty() {
            bail!("configured check `{name}` has an empty argv");
        }

        if spec.timeout == Some(0) {
            bail!("configured check `{name}` has a timeout of 0; omit it for no limit");
        }

        let format = CheckFormat::parse(spec.format.as_deref().unwrap_or("exit"))
            .with_context(|| format!("configured check `{name}`"))?;

        let working_dir = spec
            .working_dir
            .map(|directory| working_dir(root, name, &directory))
            .transpose()?;

        checks.insert(
            name.clone(),
            ExternalCheck {
                name: name.clone(),
                argv: spec.argv,
                format,
                changed: spec.changed,
                timeout: spec.timeout,
                working_dir,
            },
        );
    }

    Ok(())
}

/// A check's `working_dir`: relative to the root, inside it, and existing.
/// Anything else is a configuration error rather than a run from the wrong place.
fn working_dir(root: &Path, name: &str, directory: &str) -> Result<PathBuf> {
    let path = Path::new(directory);

    if path.is_absolute()
        || path.has_root()
        || path
            .components()
            .any(|component| !matches!(component, Component::Normal(_) | Component::CurDir))
    {
        bail!(
            "configured check `{name}` has working_dir `{directory}`; use a directory inside the root, relative to it"
        );
    }

    if !root.join(path).is_dir() {
        bail!("configured check `{name}` has working_dir `{directory}`, which is not a directory");
    }

    Ok(path.to_path_buf())
}

#[derive(Debug, Deserialize)]
struct CrucibleCheckReport {
    schema_version: u32,
    findings: Vec<CrucibleCheckFinding>,
}

#[derive(Debug, Deserialize)]
struct CrucibleCheckFinding {
    rule: String,
    file: String,
    #[serde(default)]
    line: usize,
    message: String,
    #[serde(default = "default_severity")]
    severity: String,
}

fn default_severity() -> String {
    "error".to_string()
}

/// The findings of a `crucible-json` document.
pub fn summarize_crucible_json(stdout: &str) -> Option<Vec<Finding>> {
    let report: CrucibleCheckReport = serde_json::from_str(stdout).ok()?;

    if report.schema_version != 1 {
        return None;
    }

    Some(
        report
            .findings
            .into_iter()
            .map(|finding| Finding {
                rule: finding.rule,
                file: finding.file,
                line: finding.line,
                message: finding.message,
                severity: finding.severity,
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {

    use tempfile::tempdir;

    use super::*;

    #[test]
    fn cargo_metadata_configures_a_check() {
        let directory = tempdir().expect("tempdir");
        let root = directory.path();
        crate::fixtures::package(
            root,
            r#"
[package.metadata.crucible.checks.sample]
argv = ["cargo", "--version"]
format = "exit"
changed = true
"#,
            "pub fn one() -> i32 { 1 }\n",
        );

        let checks = load(root).expect("configured checks");
        assert_eq!(
            vec![ExternalCheck {
                name: "sample".to_string(),
                argv: vec!["cargo".to_string(), "--version".to_string()],
                format: CheckFormat::Exit,
                changed: true,
                timeout: None,
                working_dir: None,
            }],
            checks
        );
    }

    #[test]
    fn a_configured_check_can_have_a_timeout() {
        let directory = tempdir().expect("tempdir");
        let root = directory.path();
        crate::fixtures::package(
            root,
            r#"
[package.metadata.crucible.checks.sample]
argv = ["cargo", "--version"]
timeout = 30
"#,
            "pub fn one() {}\n",
        );

        let checks = load(root).expect("configured checks");
        assert_eq!(Some(30), checks[0].timeout);
    }

    #[test]
    fn a_zero_timeout_is_rejected() {
        let directory = tempdir().expect("tempdir");
        let root = directory.path();
        crate::fixtures::package(
            root,
            r#"
[package.metadata.crucible.checks.sample]
argv = ["cargo", "--version"]
timeout = 0
"#,
            "pub fn one() {}\n",
        );

        assert!(load(root).is_err());
    }

    #[test]
    fn workspace_metadata_configures_a_check() {
        let directory = tempdir().expect("tempdir");
        let root = directory.path();
        crate::fixtures::workspace(
            root,
            "app",
            r#"
[workspace.metadata.crucible.checks.sample]
argv = ["cargo", "--version"]
format = "exit"
"#,
            "pub fn one() {}\n",
        );

        let checks = load(root).expect("configured checks");
        assert_eq!("sample", checks[0].name);
    }

    #[test]
    fn php_side_checks_in_the_general_config_are_ignored() {
        let directory = tempdir().expect("tempdir");
        let root = directory.path();
        std::fs::create_dir_all(root).unwrap();
        std::fs::write(
            root.join("crucible.toml"),
            r#"
[checks.lint]
command = ["sh", "-c", "exit 0"]

[checks.sample]
argv = ["cargo", "--version"]
format = "exit"
"#,
        )
        .unwrap();
        let config = crate::config::Config::load(root, None, false).expect("config");
        let checks = load_with(root, &config).expect("configured checks");
        assert_eq!(
            vec!["sample".to_string()],
            checks.iter().map(|c| c.name.clone()).collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_crucible_json_document_becomes_findings() {
        let stdout = r#"{
            "schema_version": 1,
            "findings": [
                { "rule": "route-handler", "file": "src/routes.rs", "line": 12, "message": "missing" }
            ]
        }"#;

        let findings = summarize_crucible_json(stdout).expect("findings");
        assert_eq!(1, findings.len());
        assert_eq!("route-handler", findings[0].rule);
        assert_eq!("src/routes.rs", findings[0].file);
        assert_eq!(12, findings[0].line);
        assert_eq!("error", findings[0].severity);
    }

    #[test]
    fn an_unknown_format_is_rejected() {
        assert!(CheckFormat::parse("toml").is_err());
    }
}
