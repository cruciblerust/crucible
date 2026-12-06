# Crucible for Rust — command-line options

`cargo crucible` and `cargo-crucible` are the same program. Cargo calls the installed
`cargo-crucible` binary and strips the subcommand name; a direct invocation works too.

## Usage

```text
cargo crucible [OPTIONS] [FILTER]
```

`FILTER` is an optional test-name filter, passed to `cargo test`.

## Options

| Option | Meaning |
|---|---|
| `--format <human\|agent\|json>` | Output format. Default: `human`. |
| `--changed` | Select the packages touched by files changed since `HEAD`; runs the whole workspace when the change is outside them. |
| `--check <checks>` | Checks to run after the tests, comma-separated. Supported in `0.1.0`: `cpd`. |
| `--list` | List tests through `cargo test -- --list` instead of running them. |
| `-h`, `--help` | Print this help. |
| `-V`, `--version` | Print the version. |

## Formats

`human` is a heading, the selection, each step and one result line. `agent` is one line per
step and a summary. `json` is the same report as a JSON document. The three carry the same
facts and the same exit code.

## Exit codes

| Code | Meaning |
|---|---|
| `0` | Every step passed. |
| `1` | A step failed. |
| `2` | The run could not proceed — metadata, git, or an invocation error. |

## Examples

```bash
# Whole workspace
cargo crucible

# Only the packages touched by the working tree
cargo crucible --changed

# The agent view, with a copy/paste check folded in
cargo crucible --changed --format agent --check cpd

# One test name, in the human view
cargo crucible cart::adds

# List tests
cargo crucible --list
cargo crucible --list --format json
```

## Checks

`--check cpd` runs `cargo cpd --format json` in the project root. It needs `cargo-cpd` on
`PATH`; a missing check is a failed step. Unknown check names are reported as an `Error` step
naming the supported set.

## Selection notes

- `target/` is ignored even without a `.gitignore` entry.
- A change to the workspace `Cargo.toml` or `Cargo.lock` runs the whole workspace.
- Without git, `--changed` runs the whole workspace rather than selecting nothing.

## Listing

`--list` prints the test names from `cargo test -- --list`, accepting both the
`path: test_name: test` and the `module::test_name: test` forms. `--format agent` prints one
`TEST name=...` line per test and a summary; `--format json` prints the names as a JSON
document.
