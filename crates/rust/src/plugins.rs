//! Report formats, subscribers and progress views as process plugins (D-050):
//! the lib's (`crucible-report`), configured in Cargo metadata,
//! `metadata.crucible.plugins`, the workspace's table and then the root
//! package's.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Result;

pub use crucible_report::plugins::*;

/// The configured plugins from `crucible.toml` when present, else Cargo
/// metadata; `--no-config` leaves none.
pub fn load_with(root: &Path, config: &crate::config::Config) -> Result<BTreeMap<String, Plugin>> {
    if config.no_config() {
        return Ok(BTreeMap::new());
    }

    if let Some(table) = config.metadata_table() {
        return configured(&table);
    }

    load(root)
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

/// The plugins one metadata table configures, `metadata.crucible.plugins`.
pub fn configured(metadata: &serde_json::Value) -> Result<BTreeMap<String, Plugin>> {
    configure(crate::runners::specs::<Spec>(
        metadata, "plugins", "plugin",
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
