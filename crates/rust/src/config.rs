//! Per-project configuration: `<root>/crucible.toml`, else
//! `<root>/tests/crucible.toml`, else Cargo metadata, else defaults.
//!
//! `--config FILE` names the file explicitly and `--no-config` skips both
//! files and Cargo metadata, leaving the built-in defaults. `cacheDirectory`
//! is relative to the root unless absolute and defaults to `target/crucible`.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

pub const FILE: &str = "crucible.toml";
pub const TESTS_FILE: &str = "tests/crucible.toml";
pub const DEFAULT_CACHE: &str = "target/crucible";

#[derive(Debug, Clone)]
pub struct Config {
    cache_directory: PathBuf,
    table: Option<Value>,
    no_config: bool,
}

impl Config {
    pub fn load(root: &Path, explicit: Option<&Path>, no_config: bool) -> Result<Self> {
        if no_config {
            return Ok(Self {
                cache_directory: root.join(DEFAULT_CACHE),
                table: None,
                no_config: true,
            });
        }

        let candidate = match explicit {
            Some(path) => {
                let path = if path.is_absolute() {
                    path.to_path_buf()
                } else {
                    root.join(path)
                };
                if !path.is_file() {
                    bail!("config file {} does not exist", path.display());
                }
                Some(path)
            }
            None => {
                let root_file = root.join(FILE);
                let tests_file = root.join(TESTS_FILE);
                if root_file.is_file() {
                    Some(root_file)
                } else if tests_file.is_file() {
                    Some(tests_file)
                } else {
                    None
                }
            }
        };

        let table = match &candidate {
            Some(path) => Some(read(path)?),
            None => None,
        };

        let cache_directory = match &table {
            Some(table) => cache_directory(table, root, &candidate)?,
            None => metadata_cache_directory(root)?.unwrap_or_else(|| root.join(DEFAULT_CACHE)),
        };

        Ok(Self {
            cache_directory,
            table,
            no_config: false,
        })
    }

    pub fn no_config(&self) -> bool {
        self.no_config
    }

    pub fn cache_directory(&self) -> &Path {
        &self.cache_directory
    }

    /// The `crucible` metadata table a file replaces Cargo metadata with.
    pub fn metadata_table(&self) -> Option<Value> {
        self.table
            .as_ref()
            .map(|table| json!({ "crucible": table.clone() }))
    }

    /// Rewrite `cargo metadata` JSON so the runners' loaders read the same
    /// config source: a file replaces the workspace table and clears package
    /// tables; `--no-config` clears them all.
    pub fn overlay_metadata(&self, metadata: &str) -> Result<String> {
        if !self.no_config && self.table.is_none() {
            return Ok(metadata.to_string());
        }

        let mut document: Value =
            serde_json::from_str(metadata).context("cargo metadata is not JSON")?;
        self.apply_metadata(&mut document);
        serde_json::to_string(&document).context("cargo metadata could not be written")
    }

    pub fn apply_metadata(&self, document: &mut Value) {
        if !self.no_config && self.table.is_none() {
            return;
        }

        if let Some(table) = &self.table
            && let Some(metadata) = document.get_mut("metadata").and_then(Value::as_object_mut)
        {
            metadata.insert("crucible".to_string(), table.clone());
        } else if self.no_config
            && let Some(metadata) = document.get_mut("metadata").and_then(Value::as_object_mut)
        {
            metadata.remove("crucible");
        }

        for package in document
            .get_mut("packages")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            if let Some(metadata) = package.get_mut("metadata").and_then(Value::as_object_mut) {
                metadata.remove("crucible");
            }
        }
    }
}

fn read(path: &Path) -> Result<Value> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("could not read {}", path.display()))?;
    let value: Value =
        toml::from_str(&text).with_context(|| format!("{} is not valid TOML", path.display()))?;
    if !value.is_object() {
        bail!("{} must be a TOML table", path.display());
    }
    Ok(value)
}

fn cache_directory(table: &Value, root: &Path, source: &Option<PathBuf>) -> Result<PathBuf> {
    let Some(value) = table.get("cacheDirectory") else {
        return Ok(root.join(DEFAULT_CACHE));
    };
    let Some(text) = value.as_str() else {
        bail!(
            "{}: cacheDirectory must be a string",
            source.as_deref().map_or_else(
                || "crucible.toml".to_string(),
                |path| path.display().to_string()
            )
        );
    };
    if text.trim().is_empty() {
        bail!("cacheDirectory cannot be empty");
    }
    let path = Path::new(text);
    Ok(if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    })
}

/// Cargo metadata fallback: workspace metadata, then the nearest package's,
/// read directly from the manifest files so no extra `cargo metadata` spawn is
/// needed just for a cache directory.
fn metadata_cache_directory(root: &Path) -> Result<Option<PathBuf>> {
    let mut directory = Some(root);
    let mut workspace = None;
    let mut package = None;

    while let Some(current) = directory {
        let manifest = current.join("Cargo.toml");
        if manifest.is_file()
            && let Ok(text) = std::fs::read_to_string(&manifest)
            && let Ok(Value::Object(document)) = toml::from_str::<Value>(&text)
        {
            if workspace.is_none()
                && let Some(value) = document
                    .get("workspace")
                    .and_then(|table| table.get("metadata"))
                    .and_then(|metadata| metadata.get("crucible"))
                    .and_then(|crucible| crucible.get("cacheDirectory"))
            {
                workspace = Some((manifest.clone(), value.clone()));
            }
            if package.is_none()
                && let Some(value) = document
                    .get("package")
                    .and_then(|table| table.get("metadata"))
                    .and_then(|metadata| metadata.get("crucible"))
                    .and_then(|crucible| crucible.get("cacheDirectory"))
            {
                package = Some((manifest.clone(), value.clone()));
            }
        }
        directory = current.parent();
    }

    let chosen = package.or(workspace);

    let Some((manifest, value)) = chosen else {
        return Ok(None);
    };
    let Some(text) = value.as_str() else {
        bail!("{}: cacheDirectory must be a string", manifest.display());
    };
    if text.trim().is_empty() {
        bail!("cacheDirectory cannot be empty");
    }
    let path = Path::new(text);
    Ok(Some(if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    }))
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;

    use super::*;

    fn tests_file_root() -> tempfile::TempDir {
        let directory = tempdir().expect("tempdir");
        let root = directory.path();
        std::fs::create_dir_all(root.join("tests")).expect("tests");
        std::fs::write(root.join(TESTS_FILE), "cacheDirectory = \".temp/tests\"\n").expect("write");
        directory
    }

    #[test]
    fn the_root_file_wins_over_tests_and_defaults() {
        let directory = tests_file_root();
        let root = directory.path();
        std::fs::write(root.join(FILE), "cacheDirectory = \".temp/root\"\n").expect("write");
        let config = Config::load(root, None, false).expect("config");
        assert_eq!(root.join(".temp/root"), config.cache_directory());
    }

    #[test]
    fn tests_file_is_the_fallback_and_no_config_skips_both() {
        let directory = tests_file_root();
        let root = directory.path();
        let config = Config::load(root, None, false).expect("config");
        assert_eq!(root.join(".temp/tests"), config.cache_directory());
        let disabled = Config::load(root, None, true).expect("config");
        assert_eq!(root.join(DEFAULT_CACHE), disabled.cache_directory());
        assert!(disabled.metadata_table().is_none());
    }

    #[test]
    fn explicit_config_is_relative_to_root_and_must_exist() {
        let directory = tempdir().expect("tempdir");
        let root = directory.path();
        std::fs::create_dir_all(root.join("config")).expect("config");
        std::fs::write(
            root.join("config/ci.toml"),
            "cacheDirectory = \".temp/ci\"\n",
        )
        .expect("write");

        let config = Config::load(root, Some(Path::new("config/ci.toml")), false).expect("config");
        assert_eq!(root.join(".temp/ci"), config.cache_directory());
        assert!(Config::load(root, Some(Path::new("missing.toml")), false).is_err());
    }

    #[test]
    fn metadata_fallback_reads_package_and_workspace_tables() {
        let directory = tempdir().expect("tempdir");
        let root = directory.path();
        std::fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nmembers = []\n\n[workspace.metadata.crucible]\ncacheDirectory = \".temp/ws\"\n",
        )
        .expect("write");
        assert_eq!(
            Some(root.join(".temp/ws")),
            metadata_cache_directory(root).expect("metadata")
        );

        std::fs::create_dir_all(root.join("app")).expect("app");
        std::fs::write(
            root.join("app/Cargo.toml"),
            "[package]\nname = \"app\"\n\n[package.metadata.crucible]\ncacheDirectory = \".temp/pkg\"\n",
        )
        .expect("write");
        assert_eq!(
            Some(root.join("app/.temp/pkg")),
            metadata_cache_directory(&root.join("app")).expect("metadata")
        );
    }

    #[test]
    fn a_bad_cache_directory_is_refused() {
        let directory = tempdir().expect("tempdir");
        let root = directory.path();
        std::fs::write(root.join(FILE), "cacheDirectory = 1\n").expect("write");
        assert!(Config::load(root, None, false).is_err());
        std::fs::write(root.join(FILE), "cacheDirectory = \"\"\n").expect("write");
        assert!(Config::load(root, None, false).is_err());
    }
}
