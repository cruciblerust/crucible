//! `--completion <shell>` (D-042): PHP Crucible's `completion <shell>`, the
//! tab-completion script generated from the parser itself, never from a list
//! kept beside it.

use clap::ValueEnum;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Shell {
    Bash,
    Zsh,
    Fish,
}

/// The script for `shell`, completing every long option `command` accepts.
pub fn script(shell: Shell, command: &clap::Command) -> String {
    let options = options(command);

    match shell {
        Shell::Bash => bash(&options),
        Shell::Zsh => zsh(&options),
        Shell::Fish => fish(&options),
    }
}

/// Every long option the parser accepts, aliases included, sorted.
fn options(command: &clap::Command) -> Vec<String> {
    let mut command = command.clone();
    command.build();
    let mut names = Vec::new();

    for arg in command.get_arguments() {
        if let Some(long) = arg.get_long() {
            names.push(long.to_string());
        }
        for alias in arg.get_all_aliases().unwrap_or_default() {
            names.push(alias.to_string());
        }
    }

    names.sort();
    names.dedup();
    names
}

fn dashed(options: &[String]) -> String {
    options
        .iter()
        .map(|option| format!("--{option}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// bash: rustup's cargo completion hands `cargo crucible …` to the
/// completion registered for `cargo-crucible` (bash-completion 2.12 or later).
fn bash(options: &[String]) -> String {
    format!(
        r#"# cargo-crucible completion for bash: eval "$(cargo crucible --completion bash)"
_cargo_crucible() {{
    local cur="${{COMP_WORDS[COMP_CWORD]}}"

    if [[ "$cur" == -* ]]; then
        COMPREPLY=( $(compgen -W "{}" -- "$cur") )
    fi
}}
complete -F _cargo_crucible cargo-crucible
"#,
        dashed(options)
    )
}

/// zsh: cargo's `_cargo` calls `_cargo-crucible` for `cargo crucible …`.
fn zsh(options: &[String]) -> String {
    format!(
        r#"#compdef cargo-crucible
# cargo-crucible completion for zsh: eval "$(cargo crucible --completion zsh)" after
# compinit, or save as _cargo-crucible on $fpath.
_cargo-crucible() {{
    local -a options
    options=({})

    if [[ "$words[$CURRENT]" == -* ]]; then
        compadd -- $options
    fi
}}
if (( $+functions[compdef] )); then
    compdef _cargo-crucible cargo-crucible
fi
"#,
        dashed(options)
    )
}

/// fish: fish's cargo completion does not hand over, so the options are
/// registered on `cargo` after `crucible`, and on `cargo-crucible`.
fn fish(options: &[String]) -> String {
    let mut lines = vec![
        "# cargo-crucible completion for fish: cargo crucible --completion fish > ~/.config/fish/conf.d/cargo-crucible.fish".to_string(),
    ];

    for option in options {
        lines.push(format!(
            "complete -c cargo -n '__fish_seen_subcommand_from crucible' -l {option}"
        ));
        lines.push(format!("complete -c cargo-crucible -l {option}"));
    }

    lines.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command() -> clap::Command {
        clap::Command::new("cargo-crucible")
            .arg(clap::Arg::new("executor").long("executor"))
            .arg(
                clap::Arg::new("changed")
                    .long("changed")
                    .visible_alias("dirty")
                    .num_args(0..=1),
            )
            .arg(clap::Arg::new("filter"))
    }

    #[test]
    fn every_script_offers_every_long_option_and_alias() {
        for shell in [Shell::Bash, Shell::Zsh, Shell::Fish] {
            let script = script(shell, &command());

            for option in ["executor", "changed", "dirty", "help"] {
                assert!(
                    script.contains(option),
                    "{shell:?} lacks {option}:\n{script}"
                );
            }
            assert!(
                !script.contains("filter"),
                "{shell:?} offers the filter:\n{script}"
            );
        }
    }

    #[test]
    fn bash_completes_cargo_crucible() {
        let script = script(Shell::Bash, &command());

        assert!(
            script.contains("complete -F _cargo_crucible cargo-crucible"),
            "{script}"
        );
    }

    #[test]
    fn zsh_defines_the_function_cargo_calls() {
        let script = script(Shell::Zsh, &command());

        assert!(script.starts_with("#compdef cargo-crucible\n"), "{script}");
        assert!(script.contains("_cargo-crucible() {"), "{script}");
    }

    #[test]
    fn fish_completes_on_cargo_after_crucible_and_on_the_binary() {
        let script = script(Shell::Fish, &command());

        assert!(
            script.contains(
                "complete -c cargo -n '__fish_seen_subcommand_from crucible' -l executor"
            ),
            "{script}"
        );
        assert!(
            script.contains("complete -c cargo-crucible -l executor"),
            "{script}"
        );
    }
}
