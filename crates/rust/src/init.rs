//! `--init` and `manual` (D-053).

/// The manual, built into the binary.
pub const MANUAL: &str = include_str!("../MANUAL.md");

/// The starter `crucible.toml` written at the project root.
pub fn starter() -> String {
    "\
# Crucible configuration for this project.
# cacheDirectory = \".temp/crucible\"

# Each check, runner and plugin is a table under this one, and
# `cargo crucible extensions` lists them. A check, for example:
#
# [checks.cpd]
# argv = [\"cargo\", \"cpd\", \"--format\", \"json\"]
# format = \"cpd-json\"
"
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_starter_parses_as_an_empty_config_table() {
        let starter = starter();
        let parsed: serde_json::Value = toml::from_str(&starter).expect("starter is valid TOML");
        assert!(parsed.is_object(), "{parsed}");
        assert!(parsed.get("cacheDirectory").is_none());
        assert!(
            starter
                .lines()
                .all(|line| line.is_empty() || line.starts_with('#') || line.starts_with('[')),
            "{starter}"
        );
    }

    #[test]
    fn the_manual_is_the_repositorys() {
        let manual =
            std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../MANUAL.md"))
                .expect("MANUAL.md");
        assert_eq!(manual, MANUAL);
    }
}
