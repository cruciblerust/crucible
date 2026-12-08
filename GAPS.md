# Gaps with PHP Crucible

What Rust Crucible still has to build to match PHP Crucible 2.0.0-beta.2. Each item starts with
a decision entry in DESIGN.md.

| Area | To build |
|---|---|
| Ordering and flaky tests | the history from `--executor cargo` runs: libtest's output under Cargo names no package or target for a test |
| Coverage | path coverage: back with the owner, the nightly here has no MC/DC (D-051) |
| Mutation | resume an interrupted run: back with the owner, `--iterate` does not rerun an edited file's mutants (D-052) |
| DX | `--init`; a `manual` command |
