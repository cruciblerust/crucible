# Crucible for Rust — Released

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
