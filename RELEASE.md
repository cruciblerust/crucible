# Crucible for Rust — Released

## Unreleased — the report writers

- `--format markdown` renders the report as a Markdown document with a step table and the
  failure detail.
- `--format junit` renders JUnit XML, one test case per step, for CI.
- `--format sarif` renders SARIF 2.1.0, one result per failed or errored step, for code
  scanning.
- `--format ndjson` renders a versioned event stream: one `run`, one `step` per step, one
  `summary`.
- `--list` stays `human`, `agent` and `json`; a list is not a run.
- `--changed[=<ref>]` compares with `HEAD` or a named ref; `--dirty` is the explicit working-tree
  spelling.
- `--related <file,...>` maps named files to packages; `--last-failed` reuses the packages of
  the last non-zero run from `target/crucible/last-failed.json`.
- `--check fmt` runs `cargo fmt --all -- --check`; `--check clippy` runs
  `cargo clippy --workspace --all-targets -- -D warnings`. Both are steps in the same report.
- `--check cpd` passes the same `--changed=<ref>` and reads cpd's `schema_version: 1` JSON for a
  one-line summary; an unknown schema falls back to the raw tail. cpd owns the detector.
- `--executor auto|cargo|nextest` uses nextest when installed; `--retries` and `--shard` are
  nextest options. The report names the executor and keeps the same `tests` step.
- `--format pdf` writes a plain, deterministic A4 report with the built-in Courier font: no
  timestamps, random identifiers, font files or PDF crate.
- `--doctor` checks cargo, git, metadata, nextest, cpd, fmt and clippy in the same report;
  missing optional tools are `SKIP`, required failures are errors.
- `--watch` polls tracked and untracked files and re-runs the selected packages on a change;
  `target/` and `.git/` are ignored, and PDF is refused because it is a file, not a stream.
- `--check coverage` invokes `cargo llvm-cov --workspace --summary-only`; `--check mutants` invokes
  `cargo mutants --workspace`. Both are opt-in external checks, not reimplementations.
- `--check laravel` is the first in-process framework pass: it requires a `laravel-rust`
  dependency, runs by default when `--check` is omitted, reports route handlers that are not
  functions, duplicate routes, and source files that no `mod` line reaches.
- Findings are structured (`rule`, `file`, `line`, `message`, `severity`) and rendered by every
  report writer; `agent` adds `FINDING` lines, SARIF maps them to physical locations.
- Configured checks live in `[package.metadata.crucible.checks]` or
  `[workspace.metadata.crucible.checks]`: argv, `exit` / `cpd-json` / `crucible-json`, and an
  optional `changed` flag. The tool reports facts; Crucible owns the verdict.
- One published package: `cargo-crucible` depends directly on `laravel-rust` 0.2 and requires
  Rust 1.99. The former `crucible-core` crate is merged into it.
- `--doctor` reports the linked `laravel::Application` type, so the framework dependency is used.
- `cargo publish --dry-run` packages and verifies successfully.
- D-007 through D-020 record the decisions.
- Thirty-eight tests cover the renderers, structured findings, escaping, PDF pages, exit codes,
  selection, last-failed state, cpd summary parsing, configured checks, nextest arguments,
  doctor checks, watch snapshots, the Laravel index and CLI argument handling; fmt, clippy and
  the workspace tests are clean.

## v0.1.0 — 2026-12-06

The first prototype: one loop over the real Rust test harness.

- `cargo crucible` runs `cargo test` and reports the outcome.
- `--changed` selects the Cargo packages touched by git changes, using `cargo metadata`;
  workspace changes run the whole workspace, and `target/` is ignored.
- `--check cpd` runs `cargo cpd --format json` as a step in the same report; a missing check is
  a failed step.
- `--list` lists tests through `cargo test -- --list`, handling both libtest listing forms.
- `--format human|agent|json` over one report; exit codes `0` passed, `1` a step failed, `2`
  the run could not proceed.
- Nine tests cover the report formats, exit codes, changed-file to package selection, the
  workspace-file case, listing and the cargo subcommand arguments.
- `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and
  `cargo test --workspace` are clean.

Not in this release, and deliberately so:

- `cargo nextest` as the execution contract;
- the Laravel for Rust adapter for `#[laravel::test]`, `Application` and `app = factory`;
- clippy and fmt as checks;
- JUnit/NDJSON report writers;
- test-level impact selection;
- a custom harness or a `#[crucible::test]` dialect.

The design record is `DESIGN.md`; the manual is `MANUAL.md`.
