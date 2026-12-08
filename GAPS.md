# Gaps with PHP Crucible

What Rust Crucible still has to build to match PHP Crucible 2.0.0-beta.2. Each item starts with
a decision entry in DESIGN.md.

| Area | To build |
|---|---|
| Plugins | report-format, subscriber and progress-view plugins; an `extensions` listing |
| Ordering and flaky tests | the history from `--executor cargo` runs: libtest's output under Cargo names no package or target for a test |
| Coverage | path coverage; the XML report |
| Mutation | resume an interrupted run |
| Reports | OTR, testdox, TeamCity |
| Slow tests | `--profile` with each test's share of the run time |
| DX | `--init`; a `manual` command |
