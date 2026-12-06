# Gaps with PHP Crucible

PHP Crucible is a test framework; Rust Crucible is an orchestrator and analyzer. This list compares
the surface, not the engine.

## Deliberate differences

These are not gaps to close without a new decision:

- no own test engine, dialects or PHPUnit/Pest compatibility — Cargo and nextest own the run;
- no process-isolation or worker scheduler;
- package-level selection instead of test-level impact analysis (**D-002**);
- Cargo metadata instead of `crucible.php`;
- no snapshots or browser tier;
- no PHPUnit/Pest migration tools.

## Open gaps

| Area | PHP Crucible | Rust Crucible |
|---|---|---|
| Plugin kinds | checks, report formats, subscribers, progress views, `extensions` listing | check plugins only; built-in views but no report/subscriber/progress-view registry |
| Check options | `workingDirectory` on a check | no `working_dir` for configured checks |
| Live event stream | NDJSON, text and verbose events, telemetry | NDJSON as a finished report, not a live stream |
| Selection ergonomics | suites, groups, `--exclude-filter`, test ids, file lists, `--todos` | package selectors and one Cargo/nextest filter |
| Ordering, flakiness | `--order-by`, random seed, `--repeat`, flakes, duration/defect history | nextest retries and shards only |
| Coverage depth | built-in line/branch/path coverage, thresholds, Clover/Cobertura/HTML/XML/text | `cargo llvm-cov --summary-only` as a check |
| Mutation depth | `mutate`, mutation index, score | `cargo mutants --workspace` as a check |
| Report depth | JUnit, OTR, testdox, TeamCity, Markdown, PDF, live events | human, agent, JSON, Markdown, JUnit, SARIF, NDJSON, PDF |
| Reproducible output | `--reproducible`, `SOURCE_DATE_EPOCH`, durations omitted | deterministic PDF only; no global switch |
| Exit policy | fail-on risky/skipped/deprecation/notice/warning/flaky, stop-on-* | 0/1/2 only |
| Slow-test profile | `--profile` with runtime shares | none |
| Rule discovery | `extensions` lists plugins and details | no `--rules`/`--explain`; rule ignores exist |
| DX | `--init`, `manual`, `completion`, migration tools | `--doctor` only |

## Where Rust is ahead

- framework-aware Laravel for Rust pass: routes, handlers, resources, modules, views, templates,
  commands;
- structured findings, SARIF and a dedicated `agent` format;
- check plugins configured through Cargo metadata, with timeouts and workspace/package scopes;
- one static binary, no runtime dependency.

## Closed since 0.1.2

- live console view and per-test map;
- POSIX and Windows fullscreen, raw mode and watch keys;
- rule ignores that report how many findings they suppressed;
- extra `--report` files;
- `--no-tests` analysis-only mode;
- `--test-threads` and `--jobs` pass-through.
