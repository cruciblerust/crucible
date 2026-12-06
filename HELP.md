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
| `--format <human\|agent\|json\|markdown\|junit\|sarif\|ndjson>` | Output format. Default: `human`. |
| `--changed[=<ref>]` | Select the packages touched since `HEAD`, or since `<ref>`. Runs the whole workspace when the change is outside them. `--dirty` is the working-tree spelling. |
| `--check <checks>` | Checks to run after the tests, comma-separated. Supported: `cpd`, `fmt`, `clippy`. |
| `--list` | List tests through `cargo test -- --list` instead of running them. Supports `human`, `agent` and `json`. |
| `-h`, `--help` | Print this help. |
| `-V`, `--version` | Print the version. |

## Formats

| Format | Shape |
|---|---|
| `human` | A heading, the selection, each step and one result line |
| `agent` | One line per step and a summary, with escaped detail |
| `json` | The same report as a JSON document |
| `markdown` | A Markdown document with a step table and the failure detail |
| `junit` | JUnit XML, one test case per step |
| `sarif` | SARIF 2.1.0, one result per failed or errored step |
| `ndjson` | One versioned event per line: run, step, summary |

All formats carry the same facts and the same exit code. The file writers are meant for
redirection:

```bash
cargo crucible --format markdown > report.md
cargo crucible --format junit > junit.xml
cargo crucible --format sarif > report.sarif
cargo crucible --format ndjson > events.ndjson
```

`--list` supports only `human`, `agent` and `json`; a listing is not a run.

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
# The same, spelled explicitly
cargo crucible --dirty

# Only the packages touched since main, committed or not
cargo crucible --changed=main

# The agent view, with the copy/paste and static checks folded in
cargo crucible --changed --format agent --check cpd,fmt,clippy

# One test name, in the human view
cargo crucible cart::adds

# List tests
cargo crucible --list
cargo crucible --list --format json
```

## Checks

| Check | Command |
|---|---|
| `cpd` | `cargo cpd --format json` |
| `fmt` | `cargo fmt --all -- --check` |
| `clippy` | `cargo clippy --workspace --all-targets -- -D warnings` |

A missing tool or a non-zero exit is a failed step, never a silent pass. Unknown check names are
reported as an `Error` step naming the supported set.

## Selection notes

- `--changed` and `--dirty` compare the working tree with `HEAD`, including untracked files.
- `--changed=<ref>` also includes committed changes since `<ref>`; the working tree is still
  included.
- `target/` is ignored even without a `.gitignore` entry.
- A change to the workspace `Cargo.toml` or `Cargo.lock` runs the whole workspace.
- Without git, or with a reference git cannot read, Crucible runs the whole workspace rather
  than selecting nothing.

## Listing

`--list` prints the test names from `cargo test -- --list`, accepting both the
`path: test_name: test` and the `module::test_name: test` forms. `--format agent` prints one
`TEST name=...` line per test and a summary; `--format json` prints the names as a JSON
document.
