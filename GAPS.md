# Gaps with PHP Crucible

What Rust Crucible still has to build to match PHP Crucible 2.0.0-beta.2. Each item starts with
a decision entry in DESIGN.md.

| Area | To build |
|---|---|
| Plugins | report-format, subscriber and progress-view plugins; an `extensions` listing |
| Selection | suites, groups, test ids, file lists, `--todos` |
| Test listing | `--list-tests-json` with each test's id, file and line; `path:line` runs one test (PHP D-201) |
| Ordering and flaky tests | `--order-by`, a random seed, `--repeat`, flaky-test tracking, duration and defect history |
| Coverage | path coverage; the XML report |
| Mutation | resume an interrupted run |
| Reports | OTR, testdox, TeamCity |
| Slow tests | `--profile` with each test's share of the run time |
| DX | `--init`; a `manual` command |
| Markdown | a block in another language run by the runner its tag names: `js` through a Vitest-compatible binary, any tag through its configured runner (PHP D-212; D-044) |
