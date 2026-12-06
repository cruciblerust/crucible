# Crucible for Rust — Design Record

> One decision per entry, written before the code. The PHP Crucible's method
> applies unchanged: orchestrate the real thing, never reimplement it; declare a
> foreign name or harness, never infer it; when uncertain, run more, never
> silently select less.

### D-001: the engine is the loop, not a second Rust test harness

Rust already has a test harness: `#[test]` and Cargo/libtest, plus `cargo
nextest`, doctests, `rstest`, `proptest`, `insta` and Laravel for Rust's
`#[laravel::test]`. Reimplementing that harness would fight the compiler,
lose native discovery, and compete with the tools the ecosystem already uses.

- **Crucible orchestrates.** It runs `cargo test` (and, when available,
  `cargo nextest`) and folds the outcomes into one report, one schedule and one
  exit code.
- **The framework keeps its macro.** `#[laravel::test]` stays Laravel's. The
  adapter recognises it and labels its tests; it does not shadow it.
- **A dialect is an adapter, not a reimplementation.** Native, Laravel, an
  orchestrated external binary; `rstest`/`proptest`/`insta`/`tokio::test` are
  composition inside a test, not separate dialects.
- **A custom harness is a later decision.** It is justified only when the real
  harness cannot express a lifecycle a framework test needs.

Rejected: a Rust Pest/PHPUnit clone. Rust tests are functions; a functional DSL
would be a new vocabulary on top of a macro system that already has one, and it
would not be drop-in with `#[test]`.

### D-002: selection starts at the package, then narrows

A changed file maps to the Cargo package whose directory contains it, using
`cargo metadata`; the runner passes `-p <package>` to `cargo test`. A change
outside every package (the workspace manifest, a shared lockfile) runs all
packages. The first version does not guess test-level impact: compile time and
the package graph are the honest units until a dep-info/test-level measurement
says otherwise.

✓ Measured on this repository: a change under `crates/crucible-core` selects
that package only; a change to the workspace `Cargo.toml` selects none and runs
the workspace.

Rejected: selecting by source filename inside Cargo. `cargo test` takes a test
name filter, not a file, and passing the file as a filter silently selects
nothing — the false green this project exists to avoid.

### D-003: checks are steps in the same report

`--check cpd` runs `cargo cpd --format json` after the tests and adds a step to
the same report. A missing `cargo-cpd` is a failed check, not a silent pass.
Checks will grow (clippy, fmt, a future Laravel check) without changing the
report shape.

### D-004: three formats, one report

`--format human` is for a person; `--format agent` is one line per step and a
summary, with escaped detail; `--format json` is the machine format, with the
same data. Exit codes: `0` all steps passed, `1` a step failed, `2` the run
could not proceed (metadata, git, or a broken invocation).

### D-005: the first scope is a Cargo project, not a framework fork

The binary works against any Cargo project. The Laravel for Rust adapter is a
separate crate and a separate decision; the core never depends on the framework.

### D-006: the site and its documents live in this repository

The website is `site/` in the same repository as the engine. `site/docs.html` reads the
Markdown from this repository's raw files (`README.md`, `MANUAL.md`, `HELP.md`, `DESIGN.md`,
`RELEASE.md`): one copy of each, checked beside the code, with no separate website repository
to drift. The Pages workflow publishes `site/`; a document edit is live on the next page load.

### D-007: Markdown, JUnit, SARIF and NDJSON are readers of the same report

They render the existing `Report`; they do not add execution, selection or test semantics.
Markdown is for review and archiving, JUnit for CI test tabs, SARIF for code scanning, and
NDJSON for a tool or an agent that wants one event per line. NDJSON starts with a `run` event
carrying version `1`, then one `step` event per step, then a `summary`; the version is part of
the event, so a reader can reject a shape it does not know.

`--list` remains `human`, `agent` and `json`: a list is not a run, and a JUnit or SARIF document
with no outcomes would be a false report. The exit-code contract stays D-004's `0`/`1`/`2`.
PDF is deliberately not in this decision; it needs a layout and dependency choice, not just
another serialisation.

### D-008: a selection is a ref, or the working tree

`--changed` keeps its working-tree meaning, staged, unstaged and untracked, compared with
`HEAD`; `--dirty` is the explicit spelling. `--changed=<ref>` compares with that branch or
commit, so committed changes since the ref are included as well. The working tree is always
included, because a local edit must never be skipped.

`target/` stays ignored. A workspace manifest or lockfile change still selects no package and
runs the whole workspace. An unavailable git, or a reference git cannot read, also runs the
whole workspace: the failure direction is more tests, never a silent empty selection.

Rejected: guessing a merge base. The ref is what the caller named; a merge-base heuristic would
select a different set without saying so.

### D-009: clippy and fmt are checks beside cpd

`--check cpd`, `--check fmt` and `--check clippy` have the same shape: a command, an exit code, a
duration and a detail in the one report. `fmt` runs `cargo fmt --all -- --check`; `clippy` runs
`cargo clippy --workspace --all-targets -- -D warnings`. A missing tool or a non-zero exit is a
failed step, not a silent pass.

They are checks rather than a second engine: they run after the tests, share the exit-code rule
and do not change how the tests are selected.

