# Gaps with PHP Crucible

PHP Crucible is a test framework; Rust Crucible is an orchestrator and analyzer. This list compares
the surface, not the engine, against PHP Crucible 2.0.0-beta.2.

## Deliberate differences

These are not gaps to close without a new decision:

- no own test engine, dialects or PHPUnit/Pest compatibility — Cargo and nextest own the run;
- no process-isolation or worker scheduler;
- package-level selection instead of test-level impact analysis (**D-002**);
- Cargo metadata instead of `crucible.php`;
- no snapshots or browser tier;
- no PHPUnit/Pest migration tools;
- a `.crucible.md` test file is run by rustdoc, each block its own program, with no
  `crucible.md` scope (**D-043**); PHP compiles a document's blocks into one file and reads a
  `crucible.md` scope (PHP D-208, D-210, D-211, D-213);
- checks run after the tests (**D-009**); PHP runs them before the tests and lets a stop option end
  the run at a failing check (PHP D-204).

## Not decided

PHP has these; Rust has no decision either way:

- JavaScript suites, run by a Vitest-compatible binary (PHP D-212).

## Open gaps

| Area | PHP Crucible | Rust Crucible |
|---|---|---|
| Markdown tests and duplication | the duplication check reads `.crucible.md` (PHP D-208) | `cargo cpd` reads `.rs` only; the reading belongs in cpd (**D-043**) |
| Plugin kinds | checks, report formats, subscribers, progress views, `extensions` listing | check plugins only; built-in views but no report/subscriber/progress-view registry |
| Selection ergonomics | suites, groups, test ids, file lists, `--todos` | package selectors, one Cargo/nextest filter and `--exclude-filter` |
| Test listing | `--list-tests-json` with each test's id, file and line; `path:line` runs one test (PHP D-201) | `--list` prints names only |
| Ordering, flakiness | `--order-by`, random seed, `--repeat`, flakes, duration/defect history | nextest retries and shards only |
| Coverage depth | built-in line/branch/path coverage, thresholds, Clover/Cobertura/HTML/XML/text | `cargo llvm-cov` as a check: line and branch totals, `--min`, Cobertura/HTML/text/LCOV, Clover, OpenClover and Crap4J with methods, complexity and CRAP; no path coverage |
| Mutation depth | `mutate`, mutation index, score over covered mutants, resume | `cargo mutants --workspace` after coverage: PHP's score and verdict, `--changed` via `--in-diff`; no resume |
| Report depth | JSON, SARIF, Markdown, PDF, JUnit, OTR, testdox, TeamCity | human, agent, JSON, Markdown, JUnit, SARIF, NDJSON, PDF |
| Slow-test profile | `--profile` with runtime shares | none |
| DX | `--init`, `manual`, `completion`, migration tools | `--doctor` and `--completion` (D-042); no `--init`, manual command or migration tools |

## Where Rust is ahead

- framework-aware Laravel for Rust pass: routes, handlers, resources, modules, views, templates,
  commands;
- a dedicated `agent` format;
- one static binary, no runtime dependency.

## The same on both sides

- the duplication check uses the detector's own thresholds unless the project sets them (PHP
  D-214); Rust passes none to `cargo cpd`;
- SARIF, JSON and Markdown reports;
- a deadline and a working directory on a configured check or command gate;
- the live event stream: `--log-events-json`, `-text` and `-verbose` in PHP's envelope, for the
  events both runners print; `test:start`, `test:output`, suite events and `--with-telemetry`
  have no counterpart (**D-034**);
- the exit policy: only failures fail by default, with `--fail-on-empty-test-suite`,
  `--fail-on-flaky`, `--fail-on-skipped`, `--fail-on-all-issues` and `--stop-on-failure`; risky,
  incomplete, deprecation, notice and warning have no libtest event (**D-033**);
- `--reproducible`: durations left out of what is written for machines, `SOURCE_DATE_EPOCH` or
  the epoch on the event stream and the coverage documents (**D-041**); Rust also strips the
  times and thread ids from the tool output it quotes, and stamps Crap4J, which PHP's writer
  leaves at the run's time;
- a listing of what can be named: PHP's `extensions` lists plugins, Rust's `--rules` and
  `--explain` list the Laravel rules.

## Closed since 0.1.2

- live console view and per-test map;
- POSIX and Windows fullscreen, raw mode and watch keys;
- `--test-threads` and `--jobs` pass-through.

Rule ignores, extra `--report` files and `--no-tests` shipped in 0.1.2.
