# Crucible — Released

## v1.8.2 — 2027-01-01

`cargo-crucible` 1.8.2 and its seven libs, `crucible-rules`, `crucible-events`, `crucible-report`,
`crucible-ui`, `crucible-php`, `crucible-js` and `crucible-rust`, all 1.8.2.

Changed:

- Shared one project snapshot between PHP result caching and PHPStan caching, cached JavaScript
  coverage source hashes, computed coverage summaries once for all reports, and removed repeated
  full-tree hashing and sorting work.
- Reduced hot-path allocations in CLI workers and event consumption: borrowed worker output lines,
  skipped unused cached-test collection, avoided event payload clones without a stream, and stored
  finished tests only for live or profile output.
- Parsed configured runner metadata once per run, reused runner environments in ordered runs,
  cached history sort keys, and optimized catalog ignored-test and selector lookups.
- Removed full-input copies in coverage XML SHA-1 hashing, avoided temporary coverage span vectors,
  streamed Markdown fence discovery, cached frontmatter contexts, and skipped reading frontend
  assets when no browser is declared.
- Split CLI run phases into focused helpers (`write_report`, `emit_run_header`, `run_type_tests`,
  `finish_test_summary`, `run_coverage_step`) and centralized command argument and cache-directory
  resolution.
- Consolidated XML escaping into one single-pass module and built TestDox sections and counts once
  per render; centralized report outcome counting and status classification.

Fixed:

- The configured `cacheDirectory` is now honored by PHPStan wrappers, type tests, mutation
  subcommands, and watch-mode tree stamping.
- Extra reports and watch reports use the already-loaded `--config`-aware plugin map and project
  root instead of reloading the default configuration from the current directory.
- `migrate-config` recognizes JavaScript test files through the shared `crucible_js::is_test_file`
  predicate, including `.spec.tsx` and `.test.cts`.
- `--init` creates `crucible.toml` atomically instead of checking then writing.
- Run report plugins are validated against the project configuration they came from.

## v1.8.1 — 2027-01-01

`cargo-crucible` 1.8.1 and its seven libs, `crucible-rules`, `crucible-events`, `crucible-report`,
`crucible-ui`, `crucible-php`, `crucible-js` and `crucible-rust`, all 1.8.1.

Changed:

- Split the CLI and Rust orchestration entry points into focused modules (`args`, `commands`,
  `worker`, `flow`, `runner_flow`) without changing CLI behavior or output.
- Added a compiled `glob::Glob` matcher and a cached `frontmatter::ContextReader` so repeated
  discovery, filtering and ancestor frontmatter reads avoid reparsing and redundant allocations.
- Optimized Laravel analysis with a single views/template walk, parsed-file reuse for orphan
  checks, a function-name index for route and template handlers, and incremental template target
  line counting.
- Reused compiled scan globs in PHP and JavaScript discovery, avoided per-folder allocations in
  JavaScript coverage path matching, and removed full-document CRLF copies when Markdown input
  already uses LF.

## v1.8.0 — 2026-12-30

`cargo-crucible` 1.8.0 and its seven libs, `crucible-rules`, `crucible-events`, `crucible-report`,
`crucible-ui`, `crucible-php`, `crucible-js` and `crucible-rust`, all 1.8.0.

Added:

- The experimental native CDP browser backend supports a full keyboard grammar (letters, digits,
  punctuation, named keys, function and numpad keys, and `Alt`/`Control`/`Meta`/`Shift` modifiers)
  with real key events, contenteditable `fill()`, `Page::press()`, condition waits
  (`waitForScript()`, `waitForLoadState()`, `waitForReady()`), selector wait states, navigation
  `waitUntil` modes, and `pause()`/`waitForTimeout()` that keep serving page requests.
- Native CDP performance and correctness: one isolated execution world per document, condition
  variables instead of event polling, in-page selector waits, batched accessibility calls, and
  accessibility metadata cached by DOM mutation version.
- Native CDP selectors add `label=`, `placeholder=`, `alt=`, `title=`, `testid=`, `xpath=`,
  `text-is=`, `text-matches=` and `has-text=`, and traverse open shadow roots.
- `[php.browser]` accepts `executable` for a specific Chromium-based browser (Chrome, Chromium,
  Edge, Brave, Vivaldi or Opera), `headed`/`devtools` for a visible preview window, and `endpoint`
  for a remote CDP websocket; `CRUCIBLE_BROWSER_HEADED`, `CRUCIBLE_BROWSER_DEVTOOLS` and
  `CRUCIBLE_CDP_ENDPOINT` override them (D-103).

## v1.7.0 — 2026-12-28

`cargo-crucible` 1.7.0 and its seven libs, `crucible-rules`, `crucible-events`, `crucible-report`,
`crucible-ui`, `crucible-php`, `crucible-js` and `crucible-rust`, all 1.7.0.

Added:

- PHP browser tests using the native CDP backend support Playwright-style selector chains with
  `>>` and explicit selector engines including `role=`, matching roles, accessible names, and
  states from Chromium's accessibility tree (D-102).
- PHP browser pages expose accessibility checks built into the browser tier:
  `auditAccessibility()`/`assertAccessible()`, `accessibilityTree()`, `ariaSnapshot()`,
  `accessibleName()`/`assertAccessibleName()`, `assertReflows()`,
  `assertNoHorizontalOverflow()`, `emulateMedia()`, and native-CDP `focusTrail()`/
  `assertFocusVisible()`. The audit covers 20 rules and reports `incomplete` findings for manual
  review, such as contrast over images or gradients. The audit, snapshot, tree, and
  accessible-name helpers also run through the Playwright backend (D-102).

## v1.6.0 — 2026-12-27

`cargo-crucible` 1.6.0 and its seven libs, `crucible-rules`, `crucible-events`, `crucible-report`,
`crucible-ui`, `crucible-php`, `crucible-js` and `crucible-rust`, all 1.6.0.

Fixed:

- PHP `memo()` reads back cached `null` values instead of treating them as a miss, so a memo
  whose closure returns `null` runs once across parallel workers.

## v1.5.0 — 2026-12-23

`cargo-crucible` 1.5.0 and its seven libs, `crucible-rules`, `crucible-events`, `crucible-report`,
`crucible-ui`, `crucible-php`, `crucible-js` and `crucible-rust`, all 1.5.0.

Added:

- PHP and built-in JavaScript tests support last-failed selection, retries, repeats, stable
  test-ID sharding, per-file stop-on-failure, flaky and skipped failure policies, and a
  slowest-test profile. External JavaScript workers cannot use the execution controls.
- MCP exposes last-failed selection and the run controls, including profiling.
- JavaScript result caching reuses clean per-file outcomes; runs with retries, repeats,
  sharding or stop-on-failure do not use it.
- `[js] viteConfig` chooses a Vite configuration relative to the project root; `""` disables
  it. By default Crucible looks beside the active `crucible.toml`, then lets Vite search the
  root. Module mocks also reach compiled project modules such as Vue components.
- PHP browser tests can opt into an experimental Rust-native Chromium backend with
  `[php.browser] backend = "cdp"`. Playwright remains the default; the native backend
  does not yet match all Playwright selectors and interactions.

Fixed:

- Browser tests no longer subscribe to an unsupported Playwright page-error event; uncaught
  exceptions and unhandled rejections continue to be reported.
- Workspace Clippy and duplicate-code gates pass with the merged changes.

## v1.4.0 — 2026-12-20

`cargo-crucible` 1.4.0 and its seven libs, `crucible-rules`, `crucible-events`, `crucible-report`,
`crucible-ui`, `crucible-php`, `crucible-js` and `crucible-rust`, all 1.4.0.

Added:

- PHPStan checks accept an optional `memoryLimit` (for example `"1G"`), passed to PHPStan as
  `--memory-limit`; PHPStan type tests also use it when the check declares one.

## v1.3.0 — 2026-12-19

`cargo-crucible` 1.3.0 and its seven libs, `crucible-rules`, `crucible-events`, `crucible-report`,
`crucible-ui`, `crucible-php`, `crucible-js` and `crucible-rust`, all 1.3.0.

Added:

- **Namespaced configuration and frontmatter, bound by JSON Schema** (D-101): `crucible.toml` is
  now shared top-level keys (`cacheDirectory`, `tests`, `[scan]`, `[checks]`, `[plugins]`) plus
  side tables `[php]`, `[js]` and `[rust]`; Markdown frontmatter is `crucible:` controls plus
  `meta:` custom context. Both are validated at run time against the shipped
  `crates/rules/schema/config.schema.json` and `frontmatter.schema.json` (also published under
  `site/schema/`). `cargo-crucible schema config|frontmatter` and MCP `crucible_schema` serve the
  schemas, and `cargo-crucible config`/MCP `crucible_config` now emit normalized schema 2
  (`scan`, `js.runner`, `js.runners`). `BREAKING-CHANGES.md` gives the mechanical replacements.
- **Explicit `[scan]` discovery**: `[compat] inline`/`jsFiles` are replaced by root-relative glob
  patterns `[scan] php` and `[scan] js`; scanning is still opt-in, now expresses which files, and
  skips hidden folders, `node_modules`, `vendor` and `target`.
- **Named JavaScript runners and per-document selection**: `[js] runner` is `"built-in"` or a
  name under `[js.runners.<name>]` (`script`, optional `node`); frontmatter
  `crucible.js_runner` picks a runner for one document or scope, with worker pools grouped by
  runner and the `--jobs` budget split across them.
- **Built-in JavaScript runner parity**: module mocking (`vi.mock`, `vi.hoisted`, `vi.doMock`,
  `vi.unmock`, `vi.importActual`, `vi.importMock`, auto-mocks, dynamic imports), setup/globals/
  timeouts/`jsdom`/alias/define/mock-reset test options, custom include/exclude discovery,
  Vitest-format snapshots with inline snapshot updates, and direct `[js]` reading from
  `crucible.toml` in the worker.
- **Self-selected type tests**: `types` fences under the PHP test paths are type-test documents;
  the old `typeTests` key is refused, and root `crucible.md` legacy declaration keys still warn.
- **Performance**: `[scan]` walks start at each pattern's literal directory prefix instead of the
  project root, and JavaScript frontmatter contexts are parsed once per file and reused by runner
  grouping and `meta()`.

Changed:

- `migrate-config` writes the namespaced shape (`[php]`, named `vc-test` runner, `[scan] js`).
- README, MANUAL.md, HELP.md, DESIGN.md and the site document the namespaced shape, schema,
  named runners and `BREAKING-CHANGES.md`.
- Vapor-chamber's `docs/vc-test.md` and `crucible-conformance.mjs` pin the namespaced vc-test
  worker configuration, Markdown cells and `crucible.js_runner`.

Fixed:

- PHPStan's `auto` coverage/observed-types data path also recognizes `crucible.toml` and
  `tests/crucible.toml` as Crucible project files.
- The Vite loader canonicalizes the project root and normalizes separators, and the Node loader
  passes alias targets as file URLs, so symlinked roots (macOS) and drive paths (Windows) keep
  module ids, aliases and module-mock keys on one path.
- JavaScript coverage maps V8 script paths to root-relative paths case- and separator-insensitively
  on Windows.
- Duplicate code removed from the scan walker, MCP command runner and test helpers (cpd clean).

Breaking:

- The flat `crucible.toml` and flat frontmatter shapes are refused; see `BREAKING-CHANGES.md`
  for the replacement tables and agent checklist.

## v1.2.1 — 2026-12-19

Fixed:

- Windows: `crucible-js`'s import graph strips the `\\?\` verbatim prefix from
  canonical paths, so `--related`/`--changed` selection of JavaScript test files and the graph
  tests match resolver paths on Windows as they do on Linux and macOS.

## v1.2.0 — 2026-12-19

`cargo-crucible` 1.2.0 and its seven libs, `crucible-rules`, `crucible-events`, `crucible-report`,
`crucible-ui`, `crucible-php`, `crucible-js` and `crucible-rust`, all 1.2.0.

Added:

- **The JavaScript side** (D-081): a root `crucible.md` that declares `"js": {}` runs the project's
  `*.test.*` and `*.spec.*` files on warm `node` workers with Crucible's own runner, built into the
  binary. Tests use Vitest's API (`describe`, `it`/`test`, hooks, `it.each`, `expect`); no Vitest is
  installed or started. TypeScript runs through Node's type stripping, and a project's Vite, when
  present, loads Vue single-file components, aliases and plugins. Node 22.15 or newer is required.
- `"js": {"runner": "script", "node": "node"}` starts a runner of the project's own that speaks
  `crates/js/PROTOCOL.md`. vapor-chamber's vc-test speaks it (`--crucible-worker`), so that suite
  runs in a Crucible run with the same events, live map and coverage. `js` and `vitest` are
  mutually exclusive.
- The JavaScript side joins the PHP files in one run, event stream, report, exit code, `--filter`,
  `--changed`/`--related` (Oxc import graph), history and `--coverage` (V8 precise coverage per
  test turned into the same lines/map artifacts and hashes as PHP). PHP and JavaScript workers
  run together, sharing `--jobs` in proportion to each side's files. Workers adapt in number up
  to `--jobs`, start with a V8 compile cache under the run's cache directory, and a worker that
  dies reports its file broken while a fresh worker continues. Measured on 120 Vue SFC files (240
  tests): built-in runner 1.24 s at `--jobs 1`, 0.99 s at 2, 1.02 s at 4, 1.22 s at 8; the same
  through vc-test as a worker 1.96 s, 1.64 s, 1.58 s, 1.74 s.
- The built-in JavaScript API now includes `vi.fn`/`vi.spyOn` (and `toHaveBeenCalled*`/
  `toHaveReturned*`), fake timers (`vi.useFakeTimers`, advance/run, `vi.setSystemTime`),
  `expect.extend`, `expect.poll`, and file or inline snapshots. `vi.mock` module mocking remains
  outside the built-in runner: use the `vitest` declaration or a named worker.
- **One terminal UI for every side** (D-082): the Rust side's terminal screen, presenters, live
  map and final report move to `crucible-ui` and are drawn by the PHP and JavaScript side too.
  `--view auto` and `map` draw the inline map (one cell per test, current test, elapsed/remaining
  time, progress bar, history-sized total and paging), `map-fullscreen` uses the alternate screen,
  and `plain`, `console` and `console-fullscreen` keep the report alone; other names still run a
  declared progress-view plugin. After an inline map the passed tree, problems, counts and verdict
  stay on screen. Pipes, CI, `TERM=dumb` and narrow terminals keep the plain report.

Changed:

- The PHP CLI's run counts in `run:start`, the map title (`crucible v1.2 · PHP + JavaScript`,
  `JavaScript` or `PHP`), the tests step and the summary include the JavaScript files.
- The PHP coverage driver is only looked up when PHP files run; the JavaScript side uses V8
  coverage.
- README, MANUAL.md, HELP.md, DESIGN.md and the site document the JavaScript side, its runner
  API, concurrency and the shared live views. The workspace is eight crates over one lib.
- Cross-repo conformance: vapor-chamber's CI job `crucible-worker` builds `cargo-crucible` and
  runs its vc-test worker through a fixture with `--coverage` and `--related`; Crucible's tests
  cover both runner choices and concurrent PHP/JavaScript workers.
- PHP parity (D-083): PHPUnit-style test doubles with expectation verification; a broad
  PHPUnit/Pest assertion and matcher surface; shared-format file/inline snapshots with
  `--update-snapshots`; `Gen::of()`/`property()`/`table()`; the full Pest architecture-rule
  vocabulary with `ignoring()`; an embedded PHPStan extension (expectation generics/subject
  narrowing, assertion conditions, shape narrowing) automatically used by the `phpstan` check
  and installable with `--phpstan-init`; and PHP CLI additions (`--parallel`, `--shard`,
  `--dirty`, `--exclude-filter`, `--run-test-id`, `--test-id-filter-file`, `--test-files-file`,
  `--watch`, plus `extensions`, `migrate-config`, `mutation-index`, `mutate` and the mild
  lekoala/kaly-tests harvest of `notTo*`/`value()`/`check()`/callback checks, safe `toThrow()`
  rethrowing control signals and clean `toContain()` errors), plus PHP coverage report outputs
  (`--min`, `--coverage-clover`, `--coverage-openclover`, `--coverage-cobertura`,
  `--coverage-crap4j`) and Inertia/Livewire browser helpers.

## v1.1.0 — 2026-12-18

`cargo-crucible` 1.1.0 and its five libs, `crucible-rules`, `crucible-events`, `crucible-report`,
`crucible-php` and `crucible-rust`, all 1.1.0.

Added:

- **Project configuration** (D-080): the Rust side reads `<root>/crucible.toml`, falling back to
  `<root>/tests/crucible.toml`, before Cargo metadata. The file uses the existing `checks`,
  `plugins`, `runners` and `laravel` tables plus `cacheDirectory`; a file replaces Cargo metadata.
  `--config FILE` names another file and `--no-config` ignores files and metadata, using defaults.
- `cacheDirectory` on the Rust side (default `target/crucible`, relative to the root unless
  absolute) for `history.json`, `last-failed.json`, `mutants-fingerprint`,
  `mutants-previous.json` and `changed.diff`; Cargo metadata's `cacheDirectory` remains the
  fallback when no file exists.
- The PHP side's `crucible.md` declarations gain `cacheDirectory` (default `.crucible.cache`) and
  `tests` default paths, and the PHP CLI gains `--config FILE` and `--no-config`.

Changed:

- `cargo crucible --init` now writes a starter `crucible.toml` into the project root instead of
  appending a `[package.metadata.crucible]` / `[workspace.metadata.crucible]` table to
  `Cargo.toml`; an existing `crucible.toml` exits 1. `--init` and `manual` remain (D-053).
- HELP.md, MANUAL.md and the site document the configuration file, new options and cache
  directory.

## v1.0.0 — 2026-12-13

One tool for PHP and Rust (D-062). `cargo-crucible` 1.0.0 and its five libs, `crucible-rules`,
`crucible-events`, `crucible-report`, `crucible-php` and `crucible-rust`, all 1.0.0.

Added:

- **The PHP side** (D-064): `cargo-crucible` in a PHP project's root runs its tests with a PHP
  runner built into the binary, run by the project's `php`, one process per file, `--jobs` at
  once. `*.crucible.md` test files, Crucible's API, tests written for Pest read as Pest means them;
  no PHPUnit or Pest installed. On PHP 8.4, 8.5 and 8.6; an older PHP refuses the run by name
  (D-077).
- The root `crucible.md` declares the run in one `json` fence (D-066): `bootstrap`, `declare`,
  `source`, `ini`, `environment`, `coverage`, `checks`, `impact`, `vitest`, `browser`, `plugins`.
  An unknown key refuses the run.
- The PHPUnit names that Laravel and vendor code call, answered only when declared (D-065).
- Steps, `alone()` and `eventually()`, a wait woken by a change to a path (D-068).
- Selection by the class graph and the coverage map, `--filter`, `--changed`, `--related`;
  `--coverage` with Xdebug or pcov in PHP Crucible's published cache formats, judged against
  declared floors (D-069).
- Browser tests through the project's own Playwright (D-067); the project's Vitest folded into
  the run (D-070); declared checks, `command`, `phpstan` and `phpcpd`, run before the tests
  (D-071); `--observe-types` (D-072); the inline dialect (D-073); `expect()->extend()` (D-074).
- On the PHP side, the lib's reports, readers, orders and plugins: `--format`, `--report`,
  `--teamcity`, `--testdox`, `--testdox-text`, `--testdox-html`, `--testdox-summary`, `--log-otr`,
  `--order-by`, `--random-order-seed`, `--subscriber`, `--view` (D-075).
- HELP.md's `## PHP options`, held to the PHP side's parser and usage line by a test (D-079).

Changed:

- The workspace is six crates over one lib (D-062); the rules, the event stream, the report and
  its formats, the readers, the plugins and the history are the lib's, shared by both sides.
- `cargo-crucible` reads its project (D-063): `cargo crucible` is always the Rust side, the bare
  command the side its root is. In a root with only `Cargo.toml` it is the Rust side, as before.
- The reports and events name version 1.0.0. Apart from that, the Rust side's output is 0.1.8's
  byte for byte on the 42 golden runs (`golden/rust`); its options are 0.1.8's.
- Install from a checkout with `cargo install --path crates/cli`.
- GAPS.md is gone: it had no item left.

Fixed:

- The tests pass on Windows, where 0.1.8's release run failed two: the repository checks out
  every text file with LF on every OS (`.gitattributes`), so HELP.md's table is found, and the LLVM
  tools' paths are expected as the platform joins them.
- The PHP side's reports name the published tool, `cargo-crucible`, and link to this repository
  in JUnit's `classname` and SARIF's driver, as the Rust side's do; its cache manifest's writer is
  `cargo-crucible 1.0.0`.
- An Xdebug loaded in another mode (`develop`, `debug`) gets `xdebug.mode=coverage` alone,
  instead of being loaded a second time by name with a warning from every runner (D-076).

## v0.1.8 — 2026-12-12

Published on crates.io as `cargo-crucible` 0.1.8. GAPS.md has no item left.

- `--path-coverage` measures paths, as PHP's does, on any toolchain (D-060). Each function is read
  with `syn`, its paths counted Ball–Larus style over the syntax, and a recorder inserted at every
  decision of a copy of the workspace under `target/crucible-paths/`; the copy's tests record each
  call's route. The pilot crate's 16 hand-counted paths, 8 covered, measure 50.00% (8/16).
- The coverage documents follow PHP Crucible's D-217 (D-056): a method is covered when every line
  of it ran; CRAP and percentages print as PHP's report number (26.125 is 26.12 in Clover and
  Crap4J alike); Crap4J's `<project/>` is empty.
- A run that ran no test fails by default, as PHP's does (D-057);
  `--no-fail-on-empty-test-suite` (alias `--do-not-fail-on-empty-test-suite`) passes it.
  **This changes the default**: an empty run used to pass.
- An unreadable configuration refuses the run before its tests (D-059): a manifest that does not
  parse or an invalid check ends the run with the config step alone and exit 2, as in PHP.
- A rustc without llvm-tools, as Homebrew's, gets the `llvm-cov` and `llvm-profdata` of its own
  LLVM major version from the PATH, Homebrew's llvm, Debian's and Ubuntu's
  `/usr/lib/llvm-<major>/bin` or Fedora's `/usr/lib64/llvm<major>/bin` (D-061); a variable the
  user set is kept.
- A test holds HELP.md's options table to the parser both ways (D-058); it found
  `--coverage-condition`, `--assignee` and `--issue` undocumented, and they are documented.
- D-025 takes no baseline, as PHP Crucible: a deliberate exception is marked beside its code, and
  a Laravel rule is ignored by name, with the ignore counted.
- DESIGN.md records D-055 for the condition coverage built with v0.1.7; GAPS.md carries PHP
  Crucible's D-216 to D-219 in its own terms.

## v0.1.7 — 2026-12-09

Published on crates.io as `cargo-crucible` 0.1.7.

- A rerun resumes an interrupted mutation run (D-052): when the workspace's Rust and Cargo files
  and the `--changed` diff are unchanged, Crucible passes cargo-mutants' `--iterate`, keeps the
  previous outcomes in the score and reports the same MSI over the whole set. If any source or
  test changed, every mutant runs again.
- `--coverage-condition` collects condition coverage where the toolchain has it (D-055): each
  operand of `if a && b` is reported as a condition of its own.
- On Windows, Clover's root and package matching, its file order and its source reads use the
  path without its verbatim prefix and with one separator.

## v0.1.6 — 2026-12-08

Published on crates.io as `cargo-crucible` 0.1.6.

- Crucible reads tools' output without colour (D-038). With `CARGO_TERM_COLOR=always`, which CI
  sets, a nextest run produced no `test:finish` event, so the live map and the event stream saw
  no test; `--fail-on-empty-test-suite` and `--fail-on-flaky` could not read nextest's `Summary`,
  so a run that ran no test passed; and report details carried escape codes. Colour is now
  removed from every captured line at capture: the same run gives 2 events, fails the empty
  suite and has a plain report.
- `--coverage-clover <file>` and `--coverage-openclover <file>` write PHP Crucible's Clover and
  OpenClover documents (D-039). llvm-cov writes neither, so Crucible builds them from llvm-cov's
  LCOV of the same run and a `syn` reading of each file: every `fn` is a method with its
  complexity and CRAP index, a statement row per measured line, `conditionals` from branch
  coverage. On Crucible's own workspace the document's elements equal llvm-cov's measured
  lines, 7131 of 7131, once functions not compiled for the target stopped being reported.
- `--coverage-crap4j <file>` writes PHP Crucible's Crap4J document over the same methods
  (D-040), with PHP's threshold of 30. On Crucible's own workspace it lists the same 493 methods,
  complexities and CRAP indexes as the Clover document of the same run. Both print an index to
  two places with a half rounded up; PHP's Clover rounds an exact half down, so it and PHP's
  Crap4J disagree there, and Crucible's two documents first did too (26.12 against 26.13).
- A `FILTER` selects doctests on both executors. The cargo executor gave the filter to cargo
  before `--`, where cargo 1.100 runs no doctest at all, so a failing doctest the filter selects
  passed; the nextest doctest step got no filter, so a failing doctest the filter left out
  failed the run. The filter now goes to libtest after `--` on every runner. The 0.1.x notes
  recorded both as executor differences; they were Crucible's.
- The coverage step counts each line once and floors its percent, as PHP does (D-035). It read
  llvm-cov's JSON summary, which counts a line holding a function and its closure twice: one
  run printed `26/33` beside a Cobertura of `25/32`, and passed `--min 78.13` it now fails at
  `78.12%`. It also rounded the percent, which 0.1.5's notes called PHP's rule; PHP floors, so
  2 of 3 lines now read `66.66%` and fail `--min 66.67`, and an uncovered line can no longer
  print `100.00%` and pass `--min 100`.
- Each coverage run starts from a clean profile (D-035). cargo-llvm-cov's `--no-report` keeps
  earlier runs' profiles, and the report merged them: with a test removed between two runs, the
  second dropped the function it no longer reached and read 22/29 (75.86%) where the truth is
  22/32 (68.75%); after a `--coverage-branch` run, a plain run counted the nightly hits as
  covered. Crucible now runs `cargo llvm-cov clean --workspace` first.
- The mutants step prints its score as PHP's `mutate` prints its MSI (D-035): one place and the
  covered count, `MSI 81.8% over 11 covered mutants (…)`, and `MSI 0.0%` with nothing covered.
  It printed `score 81.82%`, which 0.1.5's decision called PHP's score without checking.
- `--fail-on-skipped` fails the run when a selected test or doctest is ignored, PHP's skip as
  Rust's `#[ignore]` (D-033), and `--fail-on-all-issues` now includes it. 0.1.5 left it out
  because nextest's run and plain listing disagreed with libtest's count; nextest's
  `list --run-ignored only` with the run's selection agrees: on four selections of one crate,
  both executors count 2, 1, 1 and 3 ignored.
- A failed nextest run's detail names the same failure every run. nextest prints each test
  with its output in the order tests finish, so the detail's last lines ended inside whichever
  test failed last: on one crate with four failures, six runs showed five different details.
  The failures and the summary's status lines are now taken in test-name order, as libtest
  already lists them, and the six runs show the same panic.
- `--reproducible` writes the same bytes for the same code, PHP Crucible's D-138 (D-041). Two
  runs of one crate with four failures differed in every format; over six runs under the
  flag agent, JSON, NDJSON, Markdown, SARIF and PDF give one, with cargo and with nextest. They
  leave out step durations, and the times, thread ids and rustdoc's random doctest directory
  in the tool output they quote; every check step was measured. The
  event stream, Clover, OpenClover, Crap4J and Cobertura carry `SOURCE_DATE_EPOCH`, or the
  epoch; llvm-cov's HTML loses its `Created:` heading; two coverage runs a minute apart write
  the same seven files. `human`, JUnit and the live view keep real times.
- The README and the manual promised "one deterministic report", but a report has always
  carried each step's duration, so two runs of the same code never wrote the same bytes. They
  now promise what is measured: the same bytes under `--reproducible`. The PDF stays
  deterministic as D-013 says: the same report renders the same bytes.
- `--completion <bash|zsh|fish>` prints the shell completion script, PHP Crucible's
  `completion <shell>` (D-042), generated from the options themselves. It completes
  `cargo crucible --…` as well as `cargo-crucible --…`: measured in bash 5.2 through rustup's
  cargo completion and in fish 4.0, where it registers on `cargo` because fish's cargo
  completion does not hand over, and in zsh 5.9 through cargo's `_cargo`, evaluated or on
  `$fpath`.
- A `*.crucible.md` file is a test file, PHP Crucible's Markdown tests (D-043). Crucible
  finds it by its suffix and runs every code block in it with rustdoc in a `markdown` step,
  linked with the package's library, dependencies and dev-dependencies; Rust is the default
  language of a block. A failing block fails the run and is named by its file, heading and
  line; `--list`, the filter, the live map, the event stream and the exit policy include
  them.
- The `cpd` check reads `.crucible.md` files, as PHP's duplication check does (D-043).
  `cargo cpd` scans Rust alone, so Crucible compiles each file's blocks to Rust on their own
  lines and scans them with a copy of the sources; a copy in Markdown of a function in
  `src/lib.rs`, which passed the check before, now fails it, counted in the step's `clones=`
  and named on the line after it as `src/lib.rs:1-7 = tests/copy.crucible.md:4-10`.
- `--changed` names files from the workspace root when the workspace sits below the repository
  root. `git diff` named a tracked change from the repository root (`app/src/lib.rs`) and an
  untracked one from the workspace (`src/new.rs`), so the changed package was not selected,
  `cargo mutants --in-diff` got paths it does not hold, and the `cpd` check passed a Markdown
  copy it fails at the repository root. A change outside the workspace is no longer listed.
- Crucible passes its own `--check cpd,fmt,clippy`: its duplication is down from 13 clones to
  none. The test, doctest and nextest argument builders, libtest's counters, Clover's method
  visit, the two template checks and the doctor's tool probes share their code, and the tests
  build their projects and reports from one `fixtures` module.
- A `.crucible.md` block in another language runs through the runner configured for its tag
  (D-044), PHP Crucible's JavaScript suite made any tool's. A runner that reads standard input
  gets the document's blocks piped in, a failure named at the Markdown's line; one that cannot,
  such as Vitest, is a report source whose own tests run as a step of its name, each named by its file. Results are
  read as Vitest's JSON, JUnit or Crucible's tests JSON; the filter and exclusions go through
  each runner's templates, and `--list` lists a runner's tests.
- Every test has an id Cargo runs it by, `<package>/<target>::<name>`, and a file and line
  (D-045): `--list-tests-json` lists them, and `cargo crucible src/cart.rs:42` runs the test
  declared there, under cargo or nextest, doctests and Markdown tests included.
- Suites, groups, ids and file lists select tests (D-046): `--testsuite` and
  `--exclude-testsuite` take Cargo's targets, `doc`, `md` and runners' names; `--group` and
  `--exclude-group` read `#[cfg_attr(any(), crucible(group = "…"))]`, an attribute rustc drops;
  `--run-test-id`, `--test-id-filter-file` and `--test-files-file`; `--list-suites`,
  `--list-groups`, and `--todos` with `--assignee` and `--issue`.
- `--list` names a runner's tests by the file the runner names, as the run does.
- `--order-by default|reverse|random|defects|duration|size`, `--random-order-seed` and
  `--repeat` (D-047) run each test alone through Crucible's own executor, with Cargo's
  environment. The random order is a seeded Fisher–Yates over SplitMix64, printed and
  replayable; `defects` and `duration` read a history of each test's last eight outcomes and
  duration, kept from Crucible's and nextest's runs. A test that passed only on a retry is
  listed in a `flaky` step with the runs it has been flaky in.
- The history keeps `--executor cargo` runs (D-054). Libtest names a result only by its module
  path, and two targets may share a name; Cargo's `Running …` and `Doc-tests …` lines name the
  binaries in the order their `running N tests` sections appear, and a `cargo test --no-run`
  artifact names each binary's package and target. A probe package with a library, an
  integration test and a doctest records `probe-app/lib::tests::quick`, `…::later` (skipped),
  `…::broken` (failed), `probe-app/test:api::outside` and
  `probe-app/doc::src/lib.rs - add (line 5)`, and `--order-by defects` then runs the failed test
  first. Libtest prints no time on stable, so an outcome keeps the last duration known. 0.1.5
  kept nextest's and Crucible's executor's runs only.
- `--profile` (D-048) lists the ten slowest tests with their share of the tests' time, from
  nextest's times or Crucible's executor's clock, every retry counted.
- `--teamcity`, `--testdox`, `--testdox-text`, `--testdox-html`, `--testdox-summary` and
  `--log-otr` (D-049): PHP Crucible's TeamCity messages, testdox documentation and Open Test
  Reporting log, as readers of the event stream, each test grouped under its file.
- Report-format, subscriber and progress-view plugins (D-050), programs in any language
  configured under `[package.metadata.crucible.plugins]`, chosen with `--report <name>=<file>`,
  `--subscriber` and `--view`; `cargo crucible extensions` lists them with the checks and
  runners, and whether each program is found.
- `--coverage-xml <dir>` (D-051) writes PHPUnit's coverage XML: `index.xml` and a document per
  source with its functions, CRAP indexes, lines and tokens.
- `--init` (D-053) appends a starter `[package.metadata.crucible]` table to `Cargo.toml`;
  `cargo crucible manual` prints the manual, built into the binary.
- Two hundred and seventy-two tests, fmt, clippy and the workspace suite are clean.

## v0.1.5 — 2026-12-08

Published on crates.io as `cargo-crucible` 0.1.5.

- The exit policy follows PHP Crucible's where Rust has the event (D-033). A run that selects no
  test passes on both executors: nextest failed it with exit 4, including a selected package with
  no tests, and now gets `--no-tests pass`. `--fail-on-empty-test-suite` fails such a run with an
  `empty-test-suite` step; the count is libtest's result lines with cargo and nextest's `Summary`.
- Both executors run every selected test after a failure. Nextest cancelled the tests not yet
  started, so a second failure went unreported and the map stopped short of 100%; it now gets
  `--no-fail-fast`, as cargo always did. `--stop-on-failure` stops at the first failure at the
  runner's granularity: nextest's `--fail-fast` between tests, cargo after the failing test
  binary; the doctests are skipped on both.
- `--fail-on-flaky` fails the run with a `flaky` step when a test passed only on retry. A flaky
  nextest run exits 0; the count is its `Summary` line (`2 passed (1 flaky)`).
- `--fail-on-all-issues` turns on every fail-on option. PHP's negations are not added: they only
  matter against a configuration twin, which Crucible for Rust does not have.
- The live event stream, PHP Crucible's (D-034): `--log-events-json <file>` writes each event as
  it happens in PHP's envelope (`ver`, `event`, `ts`, gapless `seq`), and `--log-events-text` and
  `--log-events-verbose` render the same stream for a person. Events are `run:start`,
  `test:finish`, `step:finish` and `run:finish`, read from the runners the live view already
  reads; a golden test pins the bytes and an end-to-end test runs the binary on a fresh crate.
- Coverage and mutation report PHP Crucible's numbers, read from the tools (D-035). The coverage
  step runs the tests once instrumented and shows llvm-cov's line total; `--min <percent>` fails
  it below that floor, judged as printed, so `66.67%` passes `--min 66.67` where llvm-cov's own
  `--fail-under-lines` fails. The mutants step leads with the score from cargo-mutants'
  `outcomes.json`, detected over judged. `--coverage-cobertura`, `--coverage-html` and
  `--coverage-text` write llvm-cov's reports from the same run, and `--coverage-lcov` adds LCOV.
- The mutants step runs after coverage and takes PHP's score and verdict: a missed mutant on a
  line no test ran is not covered and left out, so a crate with an untested function scores
  `81.82%` rather than `56.25%`, and the step fails only when a covered mutant escaped.
- `--coverage-branch` adds branch coverage, on a nightly toolchain as llvm-cov requires: the
  default one when it is a nightly, `cargo +nightly` otherwise, or a `missing` step naming the
  install (D-036, D-037).
- `--changed` now narrows the mutants check to the changed lines, untracked files included,
  through cargo-mutants' `--in-diff`: 12 mutants instead of the crate's 23 on a measured change.
- A tool a step needs and that is not installed is now `missing`, not a failure or an error
  (D-037). `--check coverage`, `mutants` and `cpd` reported `fail exit=101` with cargo's raw
  "no such command"; a missing nightly reported `error`; and `--executor nextest` without nextest
  ended the run with one stderr line and no report. Each is now a `missing` step naming the tool
  and its install command, exit 2, counted as `missing=N` in the summary. It is recognised from
  cargo's "no such command" or rustup's "is not installed for the toolchain" when the check
  fails, so an installed tool costs nothing extra.
- One hundred and forty-nine tests, fmt, clippy and the workspace suite are clean.

## v0.1.4 — 2026-12-07

Published on crates.io as `cargo-crucible` 0.1.4.

- The map fills one cell per nextest result. A slow test was counted once per slow notice, every
  failed, timed-out or slow test again from the lines nextest repeats after `Summary`, and a
  retried test (`TRY n`) not at all. A leaky test that passed was drawn as failed, and a test
  ended by a signal (`SIGABRT`, `SIGSEGV`) or by `LEAK-FAIL` was not drawn. The rules are in
  D-029; captured nextest runs are the test fixtures.
- A retried test that times out or is ended by a signal fills its cell. Under `--retries` nextest
  abbreviates those marks (`TRY n TMT`, `ABRT`, `SEGV`, `KILL`, `TERM`), and none was read. Only
  measured marks fill a cell.
- A configured check may set `working_dir`, a directory relative to the root, to run inside one
  package or folder; one that is absolute, leaves the root or does not exist is a configuration
  error (D-018).
- `--rules` lists the Laravel rules and what each reports; `--explain <rule>` prints one. They
  read no project and support `human`, `agent` and `json`; an unknown rule is an error (D-031).
- `--exclude-filter NAME` leaves out tests whose name contains `NAME`, repeatable; cargo, nextest
  and the doctest step each get libtest's `-- --skip NAME` (D-032).
- One hundred and eighteen tests, fmt, clippy and the workspace suite are clean.

## v0.1.3 — 2026-12-06

Published on crates.io as `cargo-crucible` 0.1.3.

- `--test-threads N` and `--jobs N` are forwarded to the executor: cargo gets
  `-- --test-threads=N` and `--jobs N`, nextest gets `--test-threads N` and `--build-jobs N`,
  and the doctest step follows both.
- A dependency-free live view (`--view auto|plain|console|map|console-fullscreen|map-fullscreen`)
  shows the phase, spinner, selection/executor and completed steps; `map` adds one cell per test,
  counts and a progress bar. Fullscreen owns the alternate screen.
- POSIX and Windows raw mode, watch keys: `q` quits and prints the last report, `r` reruns, `a`
  runs the whole workspace, `f` runs the last-failed selection. The Windows backend uses
  `GetConsoleMode`/`SetConsoleMode` and `GetConsoleScreenBufferInfo` directly, including virtual
  terminal output and input. CI, pipes and `TERM=dumb` keep the plain report.
- One hundred tests, fmt, clippy and the workspace suite are clean.

## v0.1.2 — 2026-12-06

Published on crates.io as `cargo-crucible` 0.1.2.

- Duplicate detection composes literal `.prefix(...)` groups and compares the effective URI. A
  route under a dynamic prefix is not compared, because the effective URI is unknown.
- `--no-tests` runs the check steps without the test suite or doctests; it needs a check and
  leaves the last-failed test state alone.
- `crucible.laravel.ignore` suppresses named rules; the step reports how many findings it
  suppressed, and an unknown rule is an error.
- `--report <format=path>` writes an extra report to a file while the console keeps `--format`;
  it is repeatable and creates parent directories.
- Seventy-seven tests, fmt, clippy and the workspace suite are clean.

## v0.1.1 — 2026-12-06

Published on crates.io as `cargo-crucible` 0.1.1.

- The Laravel pass resolves handlers by module suffix, not just the last path segment.
- `resource!(module)` and `resource!(module::{actions})` register the module's standard actions.
- A public CRUD handler under `http::handlers` that no route or resource registers is reported as
  `unregistered-handler`. Template `route("module::handler")` strings are checked the same way.
- A route file whose `routes` function no builder registration (`routes`, `web`, `api`,
  `channels`) reaches is reported as `unregistered-route-file`. Validated against the official
  `laravel/rust` skeleton.
- A `view("name")` string with no matching file under `resources/views` is reported as
  `view-missing`; package-namespaced names are left alone.
- A configured check may set `timeout = <seconds>`; on expiry the process group is stopped and
  the step fails with `timed out after Ns`.
- `route.view` and `route.inertia` count as GET routes for duplicate detection and are not asked
  for a handler.
- Duplicate detection normalizes parameter names (`/users/{user}` and `/users/{id}` collide) and
  treats `any` as conflicting with every method.
- An inline closure handler is a route with no path for the handler rule, and `crate::` /
  `self::` prefixes on a handler path resolve.
- Two `#[command("name")]` functions with the same name are reported as `duplicate-command`.
- Literal `extends`, `include`, `import` and `from` template targets must resolve to a file under
  `resources/views`; `ignore missing` is respected.
- Sixty-five tests, fmt, clippy and the workspace suite are clean.

## v0.1.0 — 2026-12-06

The first release, published on crates.io as `cargo-crucible` 0.1.0.

- One crate, `cargo-crucible`, and the `cargo crucible` subcommand. It depends on
  `laravel-rust` 0.2 and requires Rust 1.99.
- `cargo crucible` runs the real test harness and adds the in-process Laravel pass when the
  project depends on `laravel-rust` and has the standard `src/app.rs`.
- The Laravel pass uses `syn` to report a route handler that is not a function, a `METHOD /uri`
  registered twice, and a `.rs` file under `src/` that no `mod` line reaches.
- `--changed[=<ref>]`, `--dirty`, `--related`, `--last-failed`; package-level selection from git
  and `cargo metadata`.
- `--executor auto|cargo|nextest`, with `--retries` and hash-stable `--shard` delegated to
  nextest.
- `--check laravel|cpd|fmt|clippy|coverage|mutants|typecheck`; the Laravel pass is the default for a
  Laravel project, the rest are opt-in.
- Configured checks in `[package.metadata.crucible.checks]` or
  `[workspace.metadata.crucible.checks]`: argv, `exit` / `cpd-json` / `crucible-json`, and an
  optional `changed` flag. This is the check-plugin surface; cpd is the reference plugin and is
  installed separately with `cargo install cargo-cpd`. The tool reports facts; Crucible owns the
  verdict.
- With the nextest executor, a `doctests` step runs `cargo test --doc`; nextest alone would skip
  them. `--check typecheck` adds `cargo check --workspace --all-targets`.
- Structured findings (`rule`, `file`, `line`, `message`, `severity`) in every report writer:
  `human`, `agent`, `json`, `markdown`, `junit`, `sarif`, `ndjson` and `pdf`.
- `--doctor` reports cargo, git, metadata, nextest, cpd, fmt, clippy, llvm-cov, mutants and the
  linked `laravel::Application`; missing optional tools are `SKIP`.
- `--watch` re-runs when tracked or untracked files change; `target/` and `.git/` are ignored.
- Exit codes: `0` all steps passed, `1` a step failed, `2` the run could not proceed.
- D-007 through D-021 record the decisions.
- Forty tests, fmt, clippy and the workspace suite are clean. `cargo publish --dry-run`
  packages and verifies the crate.

Not in this release:

- more Laravel rules: route registration, resource actions, commands/listeners/jobs/policies;
- test-level impact selection (the package is the unit);
- bundled coverage or mutation tools (the checks invoke `cargo llvm-cov` and `cargo mutants`);
- a custom harness or a `#[crucible::test]` dialect.

The design record is `DESIGN.md`; the manual is `MANUAL.md`.
