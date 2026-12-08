//! `--init` and `manual` (D-053).

/// The manual, built into the binary.
pub const MANUAL: &str = include_str!("../MANUAL.md");

/// Which table `--init` writes: the root package's, or a virtual workspace's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Table {
    Package,
    Workspace,
}

/// The manifest with a starter `[<table>.metadata.crucible]` appended: the
/// text before it is kept byte for byte, comments and layout with it.
pub fn appended(manifest: &str, table: Table) -> String {
    let table = match table {
        Table::Package => "package",
        Table::Workspace => "workspace",
    };
    let mut written = manifest.to_string();
    if !written.is_empty() && !written.ends_with('\n') {
        written.push('\n');
    }
    written.push_str(&format!(
        "\n[{table}.metadata.crucible]\n\
         # Each check, runner and plugin is a table under this one, and\n\
         # `cargo crucible extensions` lists them. A check, for example:\n\
         #\n\
         # [{table}.metadata.crucible.checks.cpd]\n\
         # argv = [\"cargo\", \"cpd\", \"--format\", \"json\"]\n\
         # format = \"cpd-json\"\n"
    ));
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str =
        "[package]\nname = \"probe\" # the name\nversion = \"0.1.0\"\n\n[dependencies]\n";

    #[test]
    fn the_starter_is_appended_and_the_manifest_kept() {
        let written = appended(MANIFEST, Table::Package);

        assert!(written.starts_with(MANIFEST), "{written}");
        let starter = &written[MANIFEST.len()..];
        assert!(
            starter.starts_with("\n[package.metadata.crucible]\n"),
            "{starter}"
        );
        assert!(
            starter.contains("# [package.metadata.crucible.checks.cpd]\n"),
            "{starter}"
        );
        assert!(starter.ends_with('\n'), "{starter}");
    }

    #[test]
    fn a_manifest_with_no_final_newline_gets_one_and_a_workspace_its_own_table() {
        let written = appended("[workspace]\nmembers = [\"a\"]", Table::Workspace);

        assert!(
            written
                .starts_with("[workspace]\nmembers = [\"a\"]\n\n[workspace.metadata.crucible]\n"),
            "{written}"
        );
        assert!(
            written.contains("# [workspace.metadata.crucible.checks.cpd]\n"),
            "{written}"
        );
    }

    #[test]
    fn the_starter_parses_as_an_empty_crucible_table() {
        let written = appended(MANIFEST, Table::Package);
        let starter = &written[MANIFEST.len()..];
        let tables: Vec<&str> = starter
            .lines()
            .filter(|line| line.starts_with('['))
            .collect();
        assert_eq!(vec!["[package.metadata.crucible]"], tables);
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
