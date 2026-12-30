# Crucible — Design Record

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

✓ Measured on this repository: a change under `crates/cargo-crucible` selects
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

### D-010: related files and the last failed run are selections too

`--related <file,...>` maps the named files to packages with the same `cargo metadata` rule as
`--changed`; a file outside every package runs the whole workspace. `--last-failed` reads the
packages recorded by the last non-zero run from `target/crucible/last-failed.json`. A passing run
clears the record; a failing run writes the selected packages, and an empty list means the whole
workspace. A missing or malformed record runs the whole workspace.

The report carries a `selection` label and, for related files, the `related` list. The output
says where the set came from; a run that silently looks like a whole-workspace run when it was
actually a stale selection would be the false green this project avoids.

### D-011: cpd stays the detector; Crucible reads its versioned JSON

`--check cpd` passes the same `--changed=<ref>` Crucible selected with, so both tools filter the
same change; cpd still matches against the whole project. Crucible then reads cpd's
`schema_version: 1` JSON and puts a one-line summary (`clones`, orphans, duplicated percentage,
files, lines) on the step. An unknown schema or non-JSON output falls back to the raw tail.

This is the interop boundary. Crucible does not import cpd's scanner, copy its rules, or depend
on its crate; cpd does not learn Crucible's selection. A shared crate would couple two release
cycles for a contract that a versioned document already expresses.

Rejected: reimplementing clone detection in Crucible. cpd owns the measurements and the
Laravel for Rust preset; a second implementation would drift and give two answers.

### D-012: nextest is an executor, not a second report

`--executor auto` uses `cargo nextest run` when nextest is installed and falls back to
`cargo test`; `--executor cargo` and `--executor nextest` choose explicitly. An explicit
nextest that is missing is an error, not a silent fallback: the caller asked for an executor
that cannot run.

`--retries` and `--shard` are nextest options, not Crucible reimplementations. `--shard` maps to
nextest's `hash:M/N` partition, which is stable when tests are added. `--list` stays
`cargo test -- --list`; a listing is not a run.

The report's shape does not change: the executor is a label and the same `tests` step. The
execution contract is nextest's; the report, selection and exit code stay Crucible's.

The two runners stop at different granularities, measured on Rust 1.100.1 and cargo-nextest
0.9.152. Cargo builds each target into its own test binary, and libtest always runs every test in
a binary; cargo's fail-fast only skips the binaries after a failing one. Nextest runs each test as
its own process and by its own default cancels the tests not yet started after a failure: on four
tests run serially, one failure left three unrun and a second failing test unreported, the `tests`
step carried nextest's `3/4 tests were not run` warning, and the map stopped at 25%. The exit
policy (D-033) passes `--no-fail-fast` to both, so every selected test runs, and
`--stop-on-failure` gives each its own fail-fast.
By its own default, nextest fails a run with no test to run (exit 4), including a selected package
that has no tests, which is common in Rust: a binary or a proc-macro. The exit policy (D-033)
passes `--no-tests pass`, so such a package does not fail the run on either executor; a run that
ran no test at all fails in Crucible's own step, as it does in PHP Crucible (D-057).

### D-013: the PDF is a deterministic, dependency-free report view

`--format pdf` writes a plain A4 PDF with the built-in Courier font. It carries the same command,
selection, executor, changed/related files, packages, steps and result as every other reader.
There is no timestamp, no random identifier and no external font or PDF crate, so the same report
produces the same bytes.

The text is ASCII with WinAnsi-safe fallbacks for common punctuation; a character outside that
set becomes `?` rather than silently disappearing. A richer PDF with embedded fonts and full
Unicode is a separate decision if the report needs it.

Rejected for now: a PDF crate. It adds a dependency and a release surface for a document that is
a table of text; the built-in font and a small writer cover the run report.

### D-014: the doctor is a report of required and optional tools

`--doctor` is a mode, not a test run. It checks `cargo`, `git` and `cargo metadata` as required,
and `cargo nextest`, `cargo cpd`, `cargo fmt` and `cargo clippy` as optional. A missing optional
tool is `SKIP`, because the runner still works without it; a required failure is an error and
exits `2`.

The result is the same `Report` in any format. The doctor never runs tests, changes selection or
records `--last-failed` state; it answers whether the loop can run and which parts will be
skipped.

### D-015: watch is a polling loop over the same selection and report

`--watch` runs `run_report` once, then compares a fingerprint of the tracked and untracked files
(size and modification time) every 700 ms; a difference runs it again. `target/` and `.git/` are
excluded. It is deliberately a polling loop, not an OS event watcher: no new dependency, and the
same behavior on every platform.

The loop re-evaluates `--changed`, `--related` and `--last-failed` on each pass, keeps the same
checks and executor, and prints through the chosen report format. It refuses PDF because that is
a file, not a stream. Ctrl-C ends the process; there are no interactive keys in this first
version.

### D-016: coverage and mutation are external checks, not engines

`--check coverage` invokes `cargo llvm-cov --workspace --summary-only`; `--check mutants` invokes
`cargo mutants --workspace`. They are steps in the same report, with the same exit-code rule, and
are opt-in because they can be much slower than the tests.

Crucible does not instrument coverage or generate mutants. The tools own those measurements;
the step owns the command, the duration and the verdict. D-035 reads the tools' own JSON totals
for the detail, the `--min` floor and the mutation score, the way D-011 reads cpd's. This is
the same boundary as cpd: the integration is a command and a report, not a second engine.

### D-017: the Laravel check is the first in-process syntax pass

`--check laravel` is the seed of the framework-aware engine. It uses `syn` to index the project
and requires a `laravel-rust` dependency. Today it reports:

- a route handler that is not a function in the project;
- a `METHOD /uri` registered twice (parameter names are normalized, `any` conflicts with
  every method, and literal `.prefix(...)` groups are composed; a dynamic prefix skips the check);
- a `.rs` file under `src/` that no `mod` line reaches;
- a public CRUD handler in `http::handlers` that no route or `resource!` registers;
- a route file whose `routes` function no builder registration (`routes`, `web`, `api`,
  `channels`) reaches;
- a template route string (`route("module::handler")`) that does not resolve to a function;
- a `view("name")` string with no matching file under `resources/views`;
- two `#[command("name")]` functions with the same command name;
- an `extends`/`include`/`import`/`from` template target with no matching file (`ignore missing`,
  comments and raw blocks are respected).

Handler references are matched by module suffix, not just the last path segment; a leading
`crate::` or `self::` is ignored, and an inline closure is a route with no handler to resolve.
`route.view` and `route.inertia` register a GET route with no handler, so duplicate detection
sees them and the handler rule does not ask for one. Findings fail the step and go into the same
report. For a project with `laravel-rust` and the standard `src/app.rs`, the pass is the default
when `--check` is omitted; no external tool is required. The entry point is what keeps this
repository from being mistaken for an application, because the tool itself links `laravel-rust`.

The route-file and view rules were measured against a realistic `src/app.rs` +
`src/routes/web.rs` + `src/http/handlers` fixture: each fired only when the wiring or the file
was removed, and the application pass stayed clean with the wiring present. The official
`laravel/rust` skeleton also runs the pass clean; removing its `.web(routes::web::routes)`
registration fires the route-file rule. Grouped prefixes were measured on a fixture with
`/admin` and `/api` groups: the same raw URI did not collide, the same prefix did, and nested
prefixes composed. Package-namespaced view names are skipped because they resolve through an
embedded package copy.

A rule change updates this list, `HELP.md`, `MANUAL.md`, `RELEASE.md` and the site in the same
commit. The rule wording is part of the behavior; drift is a bug.

This is deliberately syntax-level. It is not a Clippy replacement, does not compile or expand
macros, and does not claim type-aware framework analysis. The next rules — route registration,
resource actions, commands/listeners/jobs/policies, test lifecycle — build on the same project
index. A Clippy lint or a rustc plugin is rejected for this layer: stable Clippy has no plugin
API, and the framework graph is the product.

### D-018: tools wire in through Cargo metadata and a process contract

A configured check lives in `[workspace.metadata.crucible.checks.<name>]` or
`[package.metadata.crucible.checks.<name>]`: an argv array, a format (`exit`, `cpd-json` or
`crucible-json`), and an optional `changed` flag. There is no separate config file and no new
parser; `cargo metadata` already exposes the table as JSON.

The process boundary is the contract. A tool reports facts; Crucible owns the verdict, the
message and the exit-code vote. Crucible passes the root, the changed ref, the packages and the
changed/related file arrays in the environment; `changed = true` appends the ref to argv for tools
that accept it. cpd can therefore be wired without either project depending on the other, and a
third-party tool uses the same table.

Rejected for now: a Rust dylib/ABI plugin system, a shared plugin crate, and a second config
language. All three add coupling or a parser without improving the process contract. D-080 later
adds an optional `crucible.toml` ahead of Cargo metadata for project settings; Cargo metadata
remains the fallback and the configured-table shape is unchanged.

A configured check runs from the root unless it sets `working_dir`, a directory relative to the
root, for a tool that must run inside one package or a non-Rust folder. A `working_dir` that is
absolute, leaves the root or is not an existing directory is a configuration error, not a run
from the wrong place. `CRUCIBLE_ROOT` and the other variables stay the same, and `changed = true`
still appends the ref. PHP Crucible's command gate takes the same option (`workingDirectory`).

### D-019: a finding is structured data

A `Finding` is `rule`, `file`, `line`, `message` and `severity`, not a line of text. The Laravel
pass and a `crucible-json` check populate it; the report writers share it. `agent` emits a
`FINDING` line, JSON carries the array, SARIF maps each finding to a physical location, JUnit
includes it in the failure text, PDF prints it, and human output keeps it readable.

This is the shared shape for a tool that wants to say more than “this step failed” without
sharing a Rust type. The process contract at D-018 is still the boundary; the fields are the
interchange vocabulary.

### D-020: one published package, and it depends on the framework

`cargo-crucible` is the one published crate. The former `crucible-rules` crate was merged into
it, so a package has no path dependency on an unpublished crate. The package depends directly on
`laravel-rust` 0.2, which is the framework the product targets and the manifest fact the list
checks. That raises the MSRV to 1.99; the core no longer pretends to be framework-agnostic.

The dependency is used, not declared decoratively: `--doctor` reports the linked
`laravel::Application` type. A no-dependency product and an awesome-list entry cannot both be
true; the product chose the framework.

### D-021: the nextest executor adds a doctest step

`cargo nextest` does not run doctests. When the executor is nextest, Crucible adds a `doctests`
step through `cargo test --doc` after the tests, so documentation examples are not silently
skipped. A binary-only package gets a `SKIP`: Rustdoc has no library target to test. With the
cargo executor, `cargo test` already runs the doctests, so no extra step is added.

`--check typecheck` is the other side of the type pass: `cargo check --workspace --all-targets`
compiles targets that the test run may not. It is opt-in because it is a second compile.

### D-022: a configured check can have a deadline

A configured check may set `timeout = <seconds>`. When it expires, Crucible stops the process
group and reports `timed out after Ns` as a step error; the run cannot hang on a plugin. `timeout
= 0` is rejected so that "stop immediately" is never a silent default. No timeout means no limit,
matching the pre-existing behavior.

The process group matters: a check like `cargo clippy` spawns children, and killing only the
direct child leaves the build running and the captured pipes open. On Unix the child is started
in its own group and the group is signalled; on other platforms the direct child is stopped. The
deadline is a safety floor, not a performance feature.

### D-023: route groups are composed for duplicate detection

A `.prefix("/admin").group(|route| ...)` group contributes its literal prefix to the URIs
recorded inside it. Nested groups compose, so `/admin` + `/v1` + `/users` is `/admin/v1/users`;
duplicate detection compares the effective URI, not the raw literal. `route.view` and
`route.inertia` routes are scoped the same way.

When the prefix is not a string literal, the effective URI is unknowable. Those routes are
recorded with `unknown_scope` and are not compared for duplicates: a guess would either invent a
collision or hide one. Handler resolution and the other rules still run. The alternative — a
raw-URI comparison — was rejected because it reports false duplicates across `/admin` and
`/api` groups, which is the case that made the rule untrustworthy on real applications.

### D-024: an analysis-only run is a first-class mode

`--no-tests` runs the check steps and the configured checks without the test suite or doctests.
It exists because an agent or a pre-commit hook often wants the wiring pass before (or instead
of) a full test run; on the official skeleton it returns in tens of milliseconds. The flag
conflicts with the test-only options (`--list`, `--retries`, `--shard`, `--filter`, `--executor`)
and with `--doctor`, so the mode is explicit. It needs at least one check (`--check` or a
configured check), and it does not update the last-failed test state, which belongs to test runs.

Rejected: making `--check` imply no tests (surprising for the common `--check` on a full run) and
a second binary (a split install for the same loop).

### D-025: a rule ignore is explicit and counted

`[package.metadata.crucible.laravel] ignore = ["view-missing"]` and the workspace equivalent
remove named rules from the Laravel step. The two lists are combined, and the step reports how
many findings it suppressed (`no findings; 2 ignored`) instead of pretending the pass was clean.
An unknown rule name is an error; a typo must not look like a suppression. Ignoring is rule-level,
not file-level: the rules are deliberately coarse, and a file glob would make the suppression
harder to audit. A baseline of hashes was rejected for 0.1.2 because it needs a state file and a
freshness policy that the check surface does not yet have.

- **No baseline, as in PHP Crucible.** Read 2026-12-10 against PHP Crucible 2.0.0-beta.2: its one
  baseline is the deprecations baseline (its D-026), keyed by file and message, and a Rust test
  run has no deprecation event to key (D-033). For findings PHP declined a stored suppression
  ("Declined: the acknowledgment ledger through DuplicationCheck"): each tool keeps its own notion
  of what counts, and a deliberate exception is marked beside its code. The Laravel rules are
  Crucible's own, so their notion is this one: a rule ignored by name, and counted.

### D-026: extra report files are written next to the console stream

`--report <format=path>` renders the same `Report` into a file in addition to the `--format`
stream. It is repeatable, creates the parent directory, and conflicts with `--list`. The console
keeps its format, so an agent can read `--format agent` while CI gets JUnit or SARIF. A failure to
write a file is an invocation error (exit 2), not a silent skip. `--watch` rewrites the files on
each iteration.

Rejected: a single `--output` that replaces stdout (loses the human/agent view) and a config
table for report paths (the command line already names the one run).

### D-027: test parallelism and build jobs are pass-through options

`--test-threads N` and `--jobs N` are forwarded to the executor instead of being interpreted:
cargo gets `-- --test-threads=N` and `--jobs N`; nextest gets `--test-threads N` and
`--build-jobs N`; the doctest step follows the same two options. The mapping is the only
translation; Crucible does not pick a default beyond the executor's own.

The flags conflict with `--list`, `--doctor` and `--no-tests` because they only describe a test
run. A Laravel application with a shared test database often needs serial tests, and a large
workspace often needs a bounded build; both are recurring CI needs, and a wrapper should not make
the user drop back to raw cargo to get them.

### D-028: the live view is POSIX-first and dependency-free

The live view is our own terminal code: a `Terminal` abstraction, a `Screen`/`Cell`/`Style`
buffer, an inline presenter and a view. POSIX is the primary backend and uses the existing
`libc` dependency for the window size; Windows will be another `Terminal` implementation, not a
different renderer. No TUI crate is added: a widget framework would outweigh a single
console/map view, and the renderer has to stay ours.

The first view is an inline console: phase, spinner, selection/executor and completed steps,
redrawn at most every 80 ms. It never runs under CI, a pipe or `TERM=dumb`; those fall back to
the plain report. It writes only for `--format human`, and `--report` files are written after the
view finishes, so a machine format and the live view never touch each other. `--view auto` is the
default on an interactive terminal, `--view plain` always keeps the finished report, and
`--view console` asks for the view explicitly.

The map, fullscreen presenter, raw mode and watch keys build on the same screen and presenter.
The live view is not used with `--doctor` or `--list`.

### D-029: the map reads the live test stream, not the report

The map fills one cell per test from the executor's own progress output. Nextest's human stderr
is line-buffered and live; its libtest JSON is block-buffered when stdout is a pipe, so the JSON
arrives as one burst at the end and cannot drive a live frame. Cargo's pretty stdout is already
line-oriented. Crucible therefore parses `PASS`/`FAIL`/`TIMEOUT`/`SKIP` lines on nextest stderr
and `test ... ok|FAILED|ignored` on cargo stdout, and takes the total from
`Starting N tests` / `running N tests`.

A known total is reserved before the work; an unknown or growing total appends cells. The map
pages when the cells exceed the window, shows the current test and a bar, and keeps the final
report unchanged. No experimental nextest flag is set and no JSON schema is required.

One cell per test means one line per result. Measured on cargo-nextest 0.9.152 with the arguments
Crucible passes: a test's result carries its `(n/N)` counter — `PASS`, `FAIL`, `TIMEOUT`, the
signal that ended it (`SIGABRT`, `SIGSEGV`, `SIGKILL`, `SIGTERM`), `LEAK` for a test that passed
but leaked handles (nextest counts it as passed) and `LEAK-FAIL` when the profile makes a leak
fail. Under `--retries` the final attempt is `TRY n` with an abbreviated mark: `PASS`, `FAIL`,
`TMT` for a timeout, and `ABRT`, `SEGV`, `KILL`, `TERM` for those signals; `TRY n TRMNTG` is a
notice. Only these measured marks fill a cell; a mark that was not measured fills none. An attempt that will be retried and a `SLOW` notice for a test still
running carry `(───)` instead and fill no cell. After `Summary`, nextest repeats the lines of the
slow, flaky and failed tests, so the stream stops reading there. A `SKIP` line carries `(───)`
and still fills a skipped cell; it is printed only when the status level asks for it, and the
`Starting N tests` total leaves skipped tests out, so those cells append. Cargo's libtest lines
repeat nothing and are read as before. The captured runs are test fixtures.

### D-030: fullscreen owns the alternate screen, raw mode owns the keys

`console-fullscreen` and `map-fullscreen` draw on the alternate screen: enter it, hide the
cursor, home every frame, and restore both on exit. POSIX raw mode is enabled for the live view so
`q`, `r`, `a`, `f` and Ctrl-C are bytes rather than signals; `Ctrl-C` is handled as an interrupt
and restores the terminal before exiting 130. A panic hook writes the restore sequence before the
default hook, and the session's `Drop` is the backstop.

The inline view uses the same raw mode and keys, so `--watch` can keep one session across runs.
`--watch` with the live view holds the frame open, waits for a file change or a key, and prints
the last report after `q`. `a` and `f` are one-shot selection overrides; `r` reruns the current
selection. POSIX uses termios; Windows uses the console API directly (`GetConsoleMode`,
`SetConsoleMode`, virtual-terminal output and input, `GetConsoleScreenBufferInfo`), with no crate
between. Other platforms use the inline view.

### D-031: the Laravel rules list and explain themselves

A rule name is what `crucible.laravel.ignore` takes and what a finding carries, yet the names were
only in the source. `--rules` lists every rule with one line on what it reports, and
`--explain <rule>` prints that line for one rule. Both are modes of their own, like `--list`: they
read no project, run nothing, write no report and exit 0. They support `human` (`name  what it
reports`), `agent` (`RULE name=… reports=…`) and `json` (`{"rules":[{"name","reports"}]}`). An
unknown rule is an error that lists the names, as it is for an ignore. The names and their lines
are one table in the Laravel pass; the ignore check reads the same table, and HELP names each rule
beside what it reports. PHP Crucible's `extensions` lists plugins and their details; this lists
the rules of the one in-process pass.

### D-032: an exclusion filter is passed through as libtest's `--skip`

`--exclude-filter <name>` leaves out the tests whose name contains `<name>`; it repeats, like
PHP Crucible's `--exclude-filter`. It is forwarded, not interpreted: every runner Crucible starts
takes the same libtest argument after `--`, measured on Rust 1.100.1 and cargo-nextest
0.9.152. Cargo gets `-- --skip <name>`, and its doctests are excluded with the rest; nextest gets
`-- --skip <name>` and leaves the excluded tests out of its `Starting N` total, so the map stays
right; the nextest doctest step gets `cargo test --doc -- --skip <name>`, so an excluded test
runs on neither executor. It combines with the positional filter: the filter selects, then the
exclusion removes. The filter goes to libtest after `--` on every runner, the doctest step
included, so both executors run the same doctests under a filter: the ones whose name contains
it. Measured on Rust 1.100.1, `cargo test <filter>` before `--` runs no doctest at all, while
`cargo test -- <filter>` runs the matching ones. An earlier text recorded that the cargo
executor ran no doctest under a filter and the nextest doctest step ran every one; those were
Crucible's argument lists, not the executors' contracts, and both are fixed.

Like `--test-threads`, it describes a test run, so it conflicts with `--list`, `--doctor` and
`--no-tests`. An exclusion that matches nothing excludes nothing; Crucible does not check the
names, because the runner owns them.

### D-033: the exit policy is PHP Crucible's, where Rust has the event

PHP Crucible's rule is that by default only failures fail the run and the run does not stop
early; everything else is opt-in. Crucible keeps that rule and the options whose event exists in
a Rust test run. The exit code is Crucible's (D-012), so the executors are made to agree with it.
Measured on Rust 1.100.1 and cargo-nextest 0.9.152.

- A run that ran no test fails, as it does in PHP (D-057): the passed and failed tests of the
  tests step and the doctest step add up to none. Cargo's count is libtest's `test result:`
  lines, one per test binary and doctest crate; nextest's is its `Summary` line's `N tests run`.
  An ignored test is not a test that ran. `--no-fail-on-empty-test-suite` passes it.
- A selected package with no tests, common in Rust (a binary or a proc-macro), is not an empty
  run while the run ran a test elsewhere. Cargo already passes such a package; nextest fails it
  with exit 4 by default, so Crucible passes `--no-tests pass` and its own step decides.
- The run does not stop at the first failure. Cargo already gets `--no-fail-fast`; nextest gets it
  too, or a failure cancels the tests not yet started and a second failure goes unreported.
- `--stop-on-failure` stops at the first failure at the runner's own granularity: nextest's
  `--fail-fast` cancels the tests not yet started; cargo without `--no-fail-fast` finishes the
  failing test binary, because libtest runs every test in a binary, and skips the binaries after
  it, the doctests included. Under nextest the doctest step is then skipped too, so neither
  executor runs doctests after a failure.
- `--fail-on-flaky` fails the run when a test passed only on retry. Only nextest retries; a flaky
  run exits 0, and its `Summary` line counts it (`3 passed (1 slow, 1 flaky)`).
- `--fail-on-all-issues` turns on every fail-on option above.

A fail-on option that applies adds a failed step after the tests, named for what it found
(`empty-test-suite`, `flaky`), so the `tests` step still says what the runner did. The options
describe a test run and conflict with `--list`, `--doctor` and `--no-tests`.

Not mapped, because a Rust test run has no such event: risky, incomplete, deprecation, notice and
warning, and a separate error outcome (a test that panics or returns `Err` fails).
`--fail-on-skipped` fails the run when a selected test is ignored, PHP's skip mapped to Rust's
`#[ignore]` (and a doctest's `ignore`), in a step named `skipped-tests`. Selected means what the
run selected: its packages, `FILTER`, shard and `--exclude-filter`. Each executor counts from
its own output. Cargo sums libtest's `N ignored` over its `test result:` lines, doctests
included. Nextest's run cannot say: its `Summary` counts an ignored and a filtered-out test
alike as `skipped` (measured `1 test run: 1 passed, 3 skipped` where 1 test was ignored), so
Crucible asks `cargo nextest list --message-format json --run-ignored only` with the run's
selection and counts the tests whose `filter-match` is `matches`, then adds the doctest step's
`N ignored`. The listing runs only when the option is on. Measured on four tests, two ignored,
filtered to one ignored test and one ignored doctest: both executors count 2, and 1 with the
ignored test excluded. An earlier text left the option unmapped because the run's `SKIP` lines
and the plain listing disagreed with libtest; `--run-ignored only` was not tried.

### D-034: the live event stream is PHP Crucible's, for the events Crucible observes

PHP Crucible writes its event stream while the run happens (`--log-events-json`, `-text`,
`-verbose`, its D-009); Crucible writes the same stream from the events it already reads from
the runners for the live view (D-029). The finished-report `--format ndjson` (D-007) stays as it
is; this is the stream, written one event at a time.

- The envelope is PHP's: `{"ver":1,"event":"<name>","ts":"<RFC 3339, microseconds, +00:00>",
  "seq":n, ...payload}`, `seq` gapless from 1, stamped by the one writer. Optional fields are
  omitted, never null, and each event is written as it happens, with no buffer.
- `run:start` `{crucible}` is first and `run:finish` `{duration, counts}` is last; `counts` holds
  `pass`, `fail` and `skip` from the `test:finish` events, and `duration` is seconds.
- `test:finish` `{id, outcome}` for each test the runner reports, `outcome` one of `pass`, `fail`
  or `skip`, `id` the name the runner prints. PHP's `duration` is left out: libtest prints none.
  Cargo prints an ignored test, so it is a `skip`; nextest at its default status level prints no
  line for one, so under nextest there is no `skip` event and `counts.skip` is 0. Asking nextest
  for `SKIP` lines would not make the two agree: it prints the same line for a test a filter left
  out (measured on cargo-nextest 0.9.152).
- `step:finish` `{name, outcome, duration, reason}` for each step of the report, outcome `pass`,
  `fail`, `error` or `skip` and `reason` its detail when there is one. PHP's `check:finish` has
  the same payload; a Rust step is also the tests, the doctests and the exit policy (D-003, D-033),
  so the event is named for the step.
- `--log-events-text <file>` writes `seq event` per line and `--log-events-verbose <file>` adds
  `key=value` for each payload field (a list or map as `[n]`), as PHP's text writer does.

Not mapped, because Crucible does not observe them: `test:start` (libtest prints a test when it
ends, and nextest prints no start line at its default status level), `test:output` per test,
`suite:start` and `suite:finish` (neither runner names a suite where the line is read), and
`run:interrupt`. `--with-telemetry` is not mapped: its peak memory is the engine's own, and here
the tests run in the runner's processes, not in Crucible's. The targets describe a test run:
they conflict with `--list`, `--doctor`, `--watch` and the rule modes.

### D-035: coverage and mutation report PHP Crucible's numbers, read from the tools

PHP Crucible prints a line-coverage summary, gates on `--min`, writes coverage reports and gives
a mutation score. Crucible keeps D-016's boundary, that the tools measure, and reads their
versioned JSON the way it reads cpd's (D-011). Measured on Rust 1.100.1, cargo-llvm-cov 0.9.4
and cargo-mutants 27.1.0.

- `--check coverage` runs the tests once instrumented, `cargo llvm-cov --workspace --no-report`,
  then reads `cargo llvm-cov report --json --summary-only`: the step detail is the line total,
  `lines 80.00% (16/20)`. One instrumented run feeds every report.
- Each run starts clean: `cargo llvm-cov clean --workspace` (with the same toolchain) runs before
  the instrumented run. cargo-llvm-cov's `--no-report` implies `--no-clean`, so its profiles
  outlive the run and the next report merges them. Measured on cargo-llvm-cov 0.9.4: with a
  test removed between two runs, the stale profile made llvm-cov drop the function it no longer
  reached ("1 functions have mismatched data"), so the second run read 22/29 where its own
  one-shot run reads 22/32; after a `--coverage-branch` run, a later plain run counted the
  nightly run's hits as covered and carried its branch records.
- A line counts once, as in PHP. llvm-cov's summary (JSON, text and LCOV's `LF`/`LH`) counts a
  line once per function with code on it, so a line where a function and its closure both
  start counts twice: measured 26/33 there against 25/32 in the same run's LCOV line records
  and its Cobertura `lines-valid`. The step and `--min` therefore read the distinct lines of
  `cargo llvm-cov report --lcov`, which Cobertura, Clover and the coverage services also
  count, and every number Crucible prints for a run agrees. The JSON summary still decides
  that a scope with no executable line fails, and carries the branch totals.
- `--min <percent>` fails the coverage step below that line coverage, and asks for the coverage
  check by itself, as in PHP. The number printed and judged is PHP's `CoveragePercent`: floored
  at two places, never rounded up, after rounding to six places (8.07% is 806.999… hundredths
  in binary); the typed floor is rounded to two places. So 2 of 3 lines read `66.66%` and fail
  `--min 66.67`, and 19 999 of 20 000 read `99.99%` and fail `--min 100`: an uncovered line
  never prints as 100%. Until 0.1.6 this entry rounded instead, printing `66.67%` and passing
  `--min 66.67`, and called that PHP's rule without reading PHP's code. A scope with no
  executable line fails, as in PHP: llvm-cov finds no coverage data and exits 1.
- `--coverage-cobertura <file>`, `--coverage-html <dir>` and `--coverage-text <file>` write
  llvm-cov's own reports from the same run (`cargo llvm-cov report --cobertura`, `--html`,
  `--text`), and each asks for the coverage check. PHP's bare `--coverage-text` prints to the
  terminal; here the console holds the report, so it takes a file. `--coverage-lcov <file>`
  adds llvm-cov's LCOV, which PHP does not write but most CI coverage services read.
- `--check mutants` takes PHP's verdict, failing when a mutant escaped, and its detail is PHP's
  score: detected ÷ covered × 100, detected being `caught` plus `timeout`. cargo-mutants
  reads no coverage, so the mutants check asks for the coverage check and runs after it, as PHP's
  `mutate` needs `--coverage` first. A missed mutant whose line llvm-cov counted 0 times (`DA:n,0`
  in `cargo llvm-cov report --lcov`) is not covered and left out of the score; the join is the
  mutant's workspace-relative `file` and `span.start.line` in `mutants.out/outcomes.json` against
  LCOV's absolute `SF` with the root stripped. A line LCOV does not list stays covered, and a
  caught mutant stays caught, since a doctest llvm-cov did not instrument may have caught it. An
  `unviable` mutant does not compile, so the suite never judged it and it is left out, as PHP
  leaves out equivalent ones. Measured on a crate with an untested function: 9 caught, 7 missed,
  5 of them on lines run 0 times, so the score is 9 ÷ 11, not 9 ÷ 16. It prints as PHP's
  `mutate` prints its MSI, one place with `printf`'s `%.1f`, then the breakdown:
  `MSI 81.8% over 11 covered mutants (9 caught, 0 timed out, 2 missed; 5 not covered)`. With
  nothing covered PHP's score is 0, so the detail reads `MSI 0.0% over 0 covered mutants`. Until
  0.1.6 it printed two places as `score 81.82%`, which this entry called PHP's score without
  reading how PHP prints it. Without coverage data the step says so and scores every judged
  mutant. cargo-mutants exits 2 when a mutant is
  missed and 3 when one only timed out; on those two the step fails only if a covered mutant was
  missed, so a timeout (detected, in PHP) or a mutant on a line no test ran passes. Any other
  exit, such as a failing baseline, keeps the tool's verdict.
- `--changed[=<ref>]` narrows the mutants check the way it narrows cpd: Crucible writes the
  change as one diff, `git diff <ref>` plus `git diff --no-index /dev/null <file>` for each
  untracked file, to `target/crucible/changed.diff` and passes `--in-diff` to cargo-mutants,
  which mutates only the lines touched. Measured: an edited function and a new untracked module
  gave 12 mutants, all in them. An empty change makes cargo-mutants exit 0 with no outcomes, so
  the step passes with nothing to score. PHP instead resumes an interrupted run and re-judges a
  mutant when its tests or files change; cargo-mutants keeps no verdicts between runs, so there
  is no resume.

Not mapped: branch coverage (`cargo llvm-cov --branch` needs a nightly toolchain), path coverage,
Clover, OpenClover, Crap4J and PHP's XML and PHP-array formats, which llvm-cov does not write, and
`Covers` targeting and coverage targets, which have no Rust attribute to read.

### D-036: branch coverage is PHP Crucible's `--coverage-branch`, on the toolchain that has it

PHP collects branches only under xdebug, "by fact, not policy", and names the missing driver.
Rust's fact is the toolchain: `cargo llvm-cov --branch` needs a nightly rustc (on stable it fails
with "the option `Z` is only accepted on the nightly compiler"). Measured on rustc
1.102.0-nightly with cargo-llvm-cov 0.9.4.

- `--coverage-branch` runs the instrumented run and every report with `--branch`, and asks for
  the coverage check. The step detail adds llvm-cov's branch total, `lines 80.00% (16/20),
  branches 75.00% (3/4)`; `--min` stays a line floor, as in PHP. Each operand of `&&` and `||` is
  a branch of its own (`a && b` measured 4 branch outcomes), and the Cobertura, LCOV, HTML and
  text reports carry the branch data from the same run.
- The toolchain: when `rustc --version` is already a nightly, plain `cargo`; otherwise
  `cargo +nightly` when `rustup run nightly rustc --version` succeeds. With neither, the
  coverage step errors and names the command, `rustup toolchain install nightly --component
  llvm-tools-preview`, as PHP names the xdebug invocation.

Not mapped here: `--path-coverage`. rustc instruments blocks, branches and conditions only (`-Z
coverage-options` accepts `block`, `branch` or `condition`); its MC/DC option was removed and
fails to compile with "incorrect value `mcdc`", so no route-through-a-function measure exists in
the toolchain. Crucible measures paths itself (D-060).

### D-037: a missing tool is `missing`, not a failure and not an error

A step reports what happened to the work asked of it: `failed` when the tool ran and found
something, `error` when Crucible or the tool broke while running, and now `missing` when the tool
it needs is not installed. Measured before this entry, with no cargo plugins reachable: `--check
coverage`, `--check mutants` and `--check cpd` each reported `fail exit=101` with cargo's raw
"no such command" text, which reads exactly like a check that found problems, and a missing
nightly for `--coverage-branch` reported `error`. `--doctor` already knew each tool as "not
available", and its module comment promised that `--check cpd` itself would say what is missing.

- Crucible runs the check and recognises a missing tool from the failure itself, so a run with
  every tool installed pays nothing for it: cargo's `error: no such command: `<tool>`` with exit
  101 when the plugin is not on the path, and rustup's `error: 'cargo-<tool>' is not installed
  for the … toolchain` with exit 1 when a component is not (both measured; `cargo fmt --check`
  with a diff also exits 1, without that text). Both are matched with ANSI colour removed: CI
  colours cargo's `error` and rustup's `error:`, and the first CI run failed on exactly that.
  An up-front `cargo <tool> --version` probe cost
  about 12 ms per check on every run. Should either wording change, the step falls back to
  `failed` with the raw text, never to a pass. A recognised step is `missing`, its detail names
  the tool and the command that installs it:
  - `coverage`: `cargo install cargo-llvm-cov`; `mutants`: `cargo install cargo-mutants`;
  - `cpd`: `cargo install cargo-cpd`; `fmt`: `rustup component add rustfmt`;
  - `clippy`: `rustup component add clippy`;
  - `--coverage-branch` without a nightly: `rustup toolchain install nightly --component
    llvm-tools-preview`;
  - `--executor nextest` without nextest: `cargo install cargo-nextest --locked`.
- Crucible never installs anything itself, as PHP's browser tier says of Playwright.
- `missing` exits 2, the code for a run that could not do what was asked, as PHP's missing
  coverage driver does. The summary counts it apart, `missing=N`, and its status is `missing`
  when nothing errored. The human report writes `MISSING` and the agent `outcome=missing`, the
  live view `MISS` in its four-column slot; JSON, NDJSON and the event stream use the word
  `missing`; JUnit writes an `<error message="missing">` and SARIF a `crucible/missing-tool`
  result. A missing executor is a step too, where it used to end the run with one line on stderr
  and no report, and the checks still run.

### D-038: Crucible reads tools' output without colour

Crucible reads what a runner or check prints as data, for the live view, the event stream, the
exit policy and the report, and never shows it raw: streamed lines go to its parsers only. A
tool that colours its output when asked (`CARGO_TERM_COLOR=always`, which CI sets) therefore
broke that reading. Measured on cargo-nextest 0.9.152 with one passing and one failing test:
plain, the run produced 2 `test:finish` events; coloured, 0, so the live map and the event
stream saw no test, `--fail-on-empty-test-suite` passed a run that ran no test because the
`Summary` line no longer parsed, and the report detail carried escape codes. libtest's output
under cargo is not coloured and was unaffected.

Every captured line and stream, buffered, streamed or under a timeout, has its ANSI CSI sequences
(`ESC [ … final byte`) removed at capture, before any parser or report sees it. One place rather
than a `--color never` per tool: not every tool has the switch, and a tool added later is covered
by the same rule.

### D-039: Clover and OpenClover are PHP Crucible's documents, from llvm-cov's lines and `syn`

llvm-cov measures; it writes no Clover. Crucible writes PHP Crucible's Clover and OpenClover
documents from llvm-cov's own line hits and a `syn` reading of each source file, the way it
writes SARIF and JUnit: the numbers are the tool's, the format is Crucible's. PHP's D-100 found
its first Clover wrong for carrying statement lines only, so the method structure is required.

- Lines: `cargo llvm-cov report --lcov` (`--branch` too under `--coverage-branch`) from the
  same instrumented run. `DA:<line>,<hits>` is a statement; `BRDA` records are the conditionals,
  zero without `--coverage-branch`, as in PHP. Each line counts once, as the coverage step
  counts it (D-035): llvm-cov's summary counts a line where a function and its closure both
  start twice, 33 against 32 distinct, and 34 against 34 once the closure became a named
  function.
- Methods: every `fn` item, free, in an `impl` or a trait default, read with `syn`. llvm-cov's
  own function records carry mangled names (`_RNvMCs…7Counter4bump`), and PHP judges a method
  from its lines anyway: entered when a line of its span ran, covered when every line of it did
  (D-056). A closure folds into the function
  it is written in; llvm-cov counts it as a function of its own, so `methods` can be below
  llvm-cov's function total (7 against 8, measured on a crate with one closure). A test
  function in the file is a method like any other, as llvm-cov counts its lines. A function
  with no llvm-cov line in its span was not compiled for this target (`#[cfg(windows)]` on
  Linux) and is not reported, as its lines are not: measured on Crucible's own workspace,
  reporting them added 12 elements no run could cover.
- Rust has no classes: `classes="0"` and no `<class>` element, which is a true statement, not
  an omission. With no class to carry it, a method's name is its path inside the file, the
  inline modules and the `impl` or trait type it is in (`Counter::bump`, `tests::bumps`); a
  method is static, for OpenClover's signature, when an `impl` function takes no `self`. The
  package is the Cargo package that holds the file. Visibility is `public` for
  `pub`, `package` for `pub(crate)`, `pub(super)` and `pub(in …)`, `private` otherwise.
- Complexity is PHP's decision-point count mapped to Rust: one, plus each `if` (an `else if`
  is an `if`), `while`, `for`, `&&`, `||`, match guard and `?`, and each `match` arm after the
  first. A `match` of n arms is n paths, as a `switch` of n−1 cases and a default is in PHP. A
  closure's points count toward its function.
- CRAP is PHP's curve on the method's line coverage: c²+c at 0%, c at 95% or more, otherwise
  c²·(1−cov)³+c.
- `loc` is the file's lines; `ncloc` is those minus the lines holding only a comment, where a
  line is code when a token starts on it or a multi-line token spans it, and a doc comment is a
  comment although `syn` reads it as an attribute.
- The document, attribute order, method rows replacing the statement row on their line and the
  metrics are PHP's, for Clover and for OpenClover's framing (basename beside the path,
  `signature`, complexity in every metrics block, `clover="3.2.0"`). OpenClover's package
  metrics are that package's own sums, as PHP's are.
- `--coverage-clover <file>` and `--coverage-openclover <file>` ask for the coverage check. A
  source file outside the root, a dependency or the standard library, is not reported.

### D-040: Crap4J is PHP Crucible's document, from the Clover methods

`--coverage-crap4j <file>` writes PHP Crucible's Crap4J document from the same methods,
complexity, line coverage and CRAP index the Clover report reads (D-039), so the two hold the
same methods with the same numbers. A function llvm-cov did not measure is left out here too.
Both print an index by PHP's one report-number rule (D-056): two places, an exact half to the
even digit, then no trailing zero and no bare point, so 26.125 prints `26.12` in both. On
Crucible's own workspace 2 of 492 methods sat on an exact half (complexity 11 and 3 at 50%
coverage); before PHP had one rule, its Clover and Crap4J printed those 0.01 apart.

- Each method: `package` is the Cargo package, `className` the path the method sits in
  (`Counter`, `tests`; empty for a function at the top of its file, since Rust has no class to
  name), `methodName` its own name, `methodSignature` and `fullMethod` PHP's signature
  (`bump()`, `private classifies()`), `crap` and `coverage` as report numbers, `complexity`.
- PHP's threshold of 30: a method at or above it is crappy, its load is c·(1−cov)+c/30 rounded,
  and the stats are PHP's: method count, crappy count, total load, total CRAP, crappy percent.
- `<project/>` is empty, as PHP's is (D-056). The timestamp is `YYYY-MM-DD HH:MM:SS` in UTC; PHP writes the
  server's local time, which std Rust cannot read without a dependency, and UTC is the zone
  every other Crucible timestamp already uses.

### D-041: `--reproducible` is PHP Crucible's, for what Rust's run writes

PHP's D-138: under the flag, two runs of the same code write the same bytes, so `cmp` answers
whether behaviour changed. No Rust format does today. ✓ Measured on a crate with one passing
and four failing tests, two runs per `--format`: all eight formats differed, with cargo and
with nextest, from the step's `duration_ms` and from the tool output a failure quotes as its
detail.

- **Durations are omitted, never zeroed** (PHP D-138 D1), in what is written for machines:
  JSON, NDJSON, Markdown, SARIF, PDF and agent (the format "that costs little context" for an
  agent; README). JUnit keeps them, as PHP's does (PHP HELP: "a duration is a result its
  consumer reads").
- **`human` and the live view keep real time.** They are the console, text for a person, and
  PHP leaves its console untouched ("the flag changes what is written for machines, not what
  is shown to you"). A `--report human=PATH` file is therefore not reproducible, and the help
  says so: a reproducible file is one of the machine formats above.
- **Timestamps** follow PHP's rule (HELP, "Reproducible output"): the event stream and the
  coverage documents take `SOURCE_DATE_EPOCH`, or the epoch when it is unset. That is the
  event stream's `ts`, Clover's and OpenClover's `generated` and `timestamp`, Crap4J's
  `<timestamp>` and Cobertura's `timestamp`. The event stream's durations stay real (PHP: "durations
  are monotonic, taken at the call site, so no clock can freeze them"): Rust's `run:finish`
  reads its duration from the run's clock (`events.rs:96`), so the frozen time is a stamp
  beside that clock, never the clock itself. Rust's report formats carry no generation time to
  omit (no time in `report.rs`).
- **PHP's Crap4J** writes `date('Y-m-d H:i:s')` and is given no clock (`Crap4jWriter.php:87`),
  so its stamp is the run's time under the flag, against PHP's own HELP. ✓ Measured on PHP
  Crucible 2.0.0-beta.2, two runs with `--reproducible` and `SOURCE_DATE_EPOCH=1700000000`:
  Crap4J stamped `15:13:46` and `15:13:53`, Clover and Cobertura `1700000000`. Crucible follows the
  HELP, as it does where PHP disagrees with itself (D-040).
- **llvm-cov's Cobertura and HTML** carry the run's time and ignore `SOURCE_DATE_EPOCH`
  (✓ measured, cargo-llvm-cov 0.9.4: `timestamp="1796742480"` and `Created: 2026-12-08 16:08`
  with `SOURCE_DATE_EPOCH=1700000000`). Crucible rewrites Cobertura's `timestamp` after
  llvm-cov writes it, and removes the HTML's `Created:` text: PHP's HTML report carries no
  date (none in `HtmlReport.php`, none in its published report).
- **Quoted tool output** loses its times and thread ids, and only those, in the formats that
  omit durations. ✓ Measured as the cause: libtest's `finished in 0.03s`, cargo's
  `Finished … in 0.04s`, rustdoc's `all doctests ran in 0.54s; merged doctests compilation
  took 0.53s`, nextest's `[   0.046s]` and `(k/n)`, and the thread id in
  `thread 'name' (21001) panicked`; with cargo, removing them made six runs of six identical.
  A failing doctest also panics in a directory rustdoc names at random
  (`/tmp/rustdoctestBMjsiM/doctest_bundle_2024.rs:6:1`), which differed between two runs in
  the tests or doctests step and in mutants' baseline; the location keeps its file, line and
  column. ✓ Measured: with fmt, clippy, cpd, coverage, mutants and typecheck failing or passing
  on one crate, three runs give one report with cargo and with nextest; the Laravel step gives
  one over three runs on Crucible's own workspace (no findings) and on a crate without
  `laravel-rust` (an error); and, measured 2026-12-10, on a crate with four findings (two
  `duplicate-route`, one `route-handler`, one `unregistered-route-file`), three
  `--no-tests --check laravel` runs write one JSON, SARIF, JUnit and NDJSON report each, every
  one carrying the findings.
  This is the one rule PHP does not have: it builds its report from its own events and quotes
  no tool's output.
- **Not this flag's job: which failure a detail shows.** With nextest the 20-line tail ends
  inside whichever test failed last, so the panic shown changes from run to run (✓ measured:
  five different results in six runs once times and thread ids are removed). That breaks the
  "one deterministic report" the README and MANUAL promise on every run, with or without the
  flag, so it is a defect fixed in the runner, red then green, before this entry's code
  (`0d0bd32`).
  libtest is not affected: ✓ measured, failures finishing `z`, `m`, `a` are listed `a`, `m`,
  `z`, in three runs of three.
- ✓ Measured after the change: six runs per format on the crate above give one result for
  agent, JSON, NDJSON, Markdown, SARIF and PDF, with cargo and with nextest; `human` and JUnit
  give six. Two coverage runs 61 seconds apart write identical Cobertura, HTML, Clover,
  OpenClover, Crap4J, LCOV and text files, stamped `0` without `SOURCE_DATE_EPOCH` and
  `1700000000` with it; their event streams differ only in durations. Without the flag the
  same run carries the real time and durations with `SOURCE_DATE_EPOCH` set, and the existing
  tests of the formats and of the event stream pass unchanged.

### D-042: `--completion <shell>` prints the shell completion script

PHP's `crucible completion <shell>`, as a flag: every mode of `cargo crucible` is one
(`--doctor`, `--list`, `--rules`, `--watch`; README), and the one free word is the test
filter. An unknown shell is a usage error, exit 2 (D-004).

- `bash`, `zsh` and `fish`, as in PHP. Generated from the parser, clap's definition of the
  options, never from a list kept beside it (PHP `CompletionCommand`). It completes the
  options, as PHP's does; a free word is a test filter, left alone.
- It must complete `cargo crucible`, the way the README runs it. Each shell hands over
  differently:
  - bash: rustup's cargo completion hands `cargo crucible --exe` to `cargo-crucible`'s
    completion as `cargo-crucible --exe` (✓ measured, bash 5.2, bash-completion 2.16).
  - fish: fish's cargo completion does not hand over (✓ measured: `cargo crucible --exe`
    completes nothing, `cargo-crucible --exe` completes); the script registers on `cargo`
    under `__fish_seen_subcommand_from crucible`, as fish's `cargo.fish` does for `cargo-asm`.
  - zsh: cargo's `_cargo` calls `_cargo-crucible` (✓ read in rustup's `_cargo`, line 372, and
    measured below).
- Crucible writes the three scripts, as PHP does. `clap_complete`'s fish script registers on
  the binary it is generated for (✓ measured with 4.6.12: `complete -c cargo-crucible -l
  executor -r`), and fish needs it on `cargo`. Aliases are offered too, as in PHP (`--dirty`).
- ✓ Measured: before the change `--completion bash` was rejected; after it every long option
  clap defines, 40 of them, is in each script, and an unknown shell exits 2. In bash 5.2 with
  rustup's cargo completion loaded, `cargo crucible --exe` completes to `--executor`,
  `cargo crucible --dir` to `--dirty` and `cargo-crucible --rep` to `--report --reproducible`.
  In fish 4.0, sourced and from `conf.d`, `cargo crucible --exe` completes to `--executor`, and
  `cargo build --` offers none of Crucible's options. In an interactive zsh 5.9 with Debian's
  `_cargo`, evaluated after `compinit` and as `_cargo-crucible` on `$fpath`,
  `cargo crucible --exe` completes to `--executor`, `--dir` to `--dirty`, `--coverage-cr` to
  `--coverage-crap4j`, `cargo-crucible --rep` lists `--report --reproducible`, and
  `cargo build --coverage` completes nothing.

### D-043: a `.crucible.md` file is a test file, run by rustdoc

The owner, 2026-12-08: PHP Crucible's Markdown test files (D-208) come to Rust; rustdoc runs
the code, as it already does well; the `.crucible.md` suffix is what finds a test file, as in
PHP; there is no `crucible.md` scope.

- **Found by its suffix.** Every `*.crucible.md` in a selected package's directory is a test
  file, found by Crucible as PHP's discovery finds it, with no `include_str!` and nothing
  written into the project. A file belongs to the package whose directory holds it (D-002).
- **Run by rustdoc, never reimplemented** (D-001). Each file is `rustdoc --test <file>` in a
  `markdown` step after the tests, linked with what Cargo gives the package's own doctests:
  its library, its dependencies and dev-dependencies by their crate names, read from `cargo
  metadata` and the `compiler-artifact` lines of `cargo test --no-run`. A file is named from
  the workspace root and runs in its package's directory (`--test-run-directory`), as Cargo
  runs doctests, so two packages' files never share a name. Every code block is a
  test named by the file, the heading above it and its line. A block needs no `rust` tag:
  Rust is the default, and a block tagged with another language (`text`, `sh`) is prose.
  ✓ Measured: in one file an untagged block (line 5) and a `rust` block (line 17) ran as
  tests, and a `text` block did not.
  ✓ Measured on a crate with a passing and a failing block: `rustdoc --test
  tests/orders.crucible.md --edition 2024 -L dependency=target/debug/deps --extern
  mdt=target/debug/libmdt.rlib` ran `tests/orders.crucible.md - Orders (line 5) ... ok` and
  `(line 11) ... FAILED`, with the library's path read from `cargo build
  --message-format=json`.
- **Each block is its own program**, as rustdoc compiles it; PHP joins a document's blocks
  into one file. Setup shared across blocks is a function of the crate or rustdoc's hidden
  `# ` lines, and the heading in each name plays D-211's anchor.
- **No `crucible.md` scope** (D-210): the suffix finds a test file, and there is no `uses()`
  for a directory to carry.
- **A filter with a space selects more, never less.** rustdoc splits its test arguments on
  whitespace and runs a test any word matches (✓ measured: `line 5` ran both blocks, `5)`
  one). "When uncertain, run more, never silently select less" (this record's preamble), so
  the filter is passed unchanged and the help says to select one with a fragment that has no
  space.
- A Markdown file the crate includes with `#[doc = include_str!(…)]` stays a doctest of the
  crate, run by the doctest step as today.
- The step takes the run's filter, exclusions and thread count as `--test-args`; an
  exclusion with a space is not passed, since rustdoc would leave a word of it behind as a
  filter and run less. It feeds the live map, the event stream and the exit policy's counts,
  is skipped after a failure under `--stop-on-failure`, and is absent when no selected package
  has a `.crucible.md`. `--list` lists the files' tests.
- ✓ Measured on a workspace of four packages: before the change a failing `.crucible.md` left
  the run passing with cargo and with nextest; after it the `markdown` step fails it and names
  `app/tests/broken.crucible.md - Broken (line 3)`. A block using the package's dependency and
  dev-dependency passes, as does one in a package with no library (std alone); a block reading
  `Cargo.toml` reads its own package's; the event stream carries each test as `test:finish`;
  the filter `Std_only` ran that file alone; `--list` lists the four; three `--reproducible`
  runs give one report. On Crucible's own workspace, which has no `.crucible.md`, the run is
  unchanged.
- **Read by the duplication check, as PHP's is** (PHP D-208). `cargo cpd` scans `.rs` files
  alone (measured: with one function in `src/lib.rs`, a copy in `src/copy.rs` and another in a
  `.crucible.md`, it counted 2 files and the one clone between the `.rs` files). cpd owns
  detection (D-011); Crucible owns handing it the code, as PHP compiles a `.crucible.md` into
  a folder of the run's own and adds it to the detector's paths. `cargo cpd` takes one path,
  so the folder holds a copy of what cpd reads (the `.rs` files and manifests git does not
  ignore) and each `.crucible.md` as `<path>.crucible.md.rs`: a Rust block (rustdoc's rule) is
  a function of its own, its fences the function's first and last lines, a hidden `# ` line its
  code, every other line blank, so a line is the Markdown's. That scan runs with
  `--no-orphans`; the project's own scan keeps the orphans and the clones between `.rs` files,
  and the second adds the clones that touch a Markdown file, named by the `.md`. Under
  `--changed` it keeps those that touch a file changed since the reference, as cpd's
  `--changed` does. The folder is removed after the scan. The step's summary counts them in
  `clones=` and names each on a line after it, so the summary agrees with the verdict.
- ✓ Measured: with `tests/copy.crucible.md` copying `src/lib.rs`'s function, the check passed
  before the change (`clones=0`) and fails after it with `exit=1` and
  `src/lib.rs:1-7 = tests/copy.crucible.md:4-10`, the block's lines in the Markdown; with
  `--changed` it passes while nothing changed and fails once the Markdown changes; the
  workspace with Markdown tests and no copy passes; no folder is left behind.

### D-044: a `.crucible.md` block's tag names its runner

The owner, 2026-12-08: approved. PHP runs a document's `js` blocks through a JavaScript suite
whose binary is any Vitest-compatible runner (PHP D-212). Rust makes the tag the key: a block in
another language is run by the runner configured for its tag, so no language is built in.

- **A runner is configured like a check plugin** (D-018), in `[package.metadata.crucible.runners.<name>]`
  or the workspace's table. The promise is in two parts, by what the runner can take. An
  untagged or `rust` block stays rustdoc's (D-043); a tag with no runner stays prose.
- **A runner that reads standard input gets the Markdown** (`stdin = true`; `<name>` is the
  block tag). A document's blocks of that tag are compiled as PHP compiles them (PHP D-208):
  every other line blank, so line N is the Markdown's line N. The code is piped to the
  `argv`, run in the package's directory; no file is written. A failure's line is the result
  shape's own, else the first `<source>:N` in its text, `source` the name the runner gives
  piped code (Node's test runner: `[eval1]`); a test is named by its `.md` and line.
- **A runner that cannot is a report source** (no `stdin`; `<name>` names the suite). Crucible
  does not hand it Markdown: its `argv` runs the tool's own tests, as the tool defines them,
  in the directory of the table that configures it, and Crucible reads the report. Vitest is
  one: it runs only files under its root that match its include pattern, never a stream.
- **The run's options are argument templates**, `{}` the value: `filter`, `skip`; an option
  with no template is not passed, so the runner runs more, never less. They go where the
  `argv` holds `{options}`, else last: Node reads its script from `-`, and an argument after
  it is the script's, not Node's. `list` is a whole
  `argv` of its own, read as Vitest's `list --json` document; a runner with none is left out
  of `--list`.
- **The result, read back**, in one of the shapes Crucible accepts, named by `format`:
  `vitest-json` (PHP D-212's contract), `junit`, or `crucible-tests-json`, Crucible's own
  per-test document (each test's name, file, line, outcome and output) for a tool that writes
  neither; D-018's `crucible-json` stays a check's findings. It is read from standard output,
  or from the file `{results}` names when the `argv` holds it. A runner that exits non-zero
  without reporting a failing test fails its step, saying so: Vitest exits 1 with no test for
  a file it refuses. Markdown runners fold into the `markdown` step, a report source into a
  step of its own name; both feed the live map, the event stream, the report and the exit
  policy. A Markdown test is named by its document, a report source's by the file the
  runner names for it, from the workspace root (Vitest's per file, JUnit's `file`, Crucible's
  `file`), else by the runner's name.
- ✓ Measured with Vitest 3, Node 24's test runner and pytest 9.2: Node runs piped code
  (`node --input-type=module --test-reporter=junit -`), resolving its imports from the working
  directory, its JUnit naming each test and a failure's line as `[eval1]:6`; Vitest (`run -`,
  `run /dev/stdin`, a file outside its root) finds no test files and exits 1; pytest `-` runs
  no test. Vitest's JSON carries each test's `location` given `--includeTaskLocation`;
  `-t {}`, `--test-name-pattern={}` and `-k {}` select, `--test-skip-pattern={}` skips.
- ✓ Built: before it, a failing `js` block left the run passing and a Vitest suite of the
  package was not run; after it, Node gets a document's `js` blocks piped and fails the
  `markdown` step at `tests/cart.crucible.md - breaks (line 13)`, the Markdown's line, its
  `import "./src/cart.mjs"` resolved from the package; Vitest runs as a `vitest` step whose
  `misses (line 4)` fails it; the filter `adds` runs that test alone in both, and
  `--exclude-filter breaks` leaves it out; `--list` lists Vitest's tests; a runner exiting 1
  with no test reported (Vitest refusing a file) fails its step instead of passing.

### D-045: a test carries its file and line; the listing speaks JSON; a line runs its test

The owner, 2026-12-08: approved. PHP D-201, for each kind of test Rust Crucible runs.

- **Location, not identity.** A test's id is what Cargo can run it by: `<package>/<target>::<name>`,
  `<target>` being `lib`, `bin:<n>`, `test:<n>`, `example:<n>`, `doc` or `md`, `<name>` libtest's
  name. So `--run-test-id` maps to `cargo test -p <package> --<target> -- --exact <name>`, and a
  moved test keeps its id.
- **The line.** A unit or integration test's file and line come from walking its target's
  module tree from the root file with `syn`, as Clover does (D-039), following `mod` and
  `#[path]`: the line of the `fn` keyword, not the attributes', as PHP's `getStartLine()`. A
  doctest's are in libtest's name (`src/lib.rs - three (line 1)`, measured); a Markdown test's
  are its document's (D-043, D-044); a report source's are the ones its runner names.
- **`--list-tests-json`.** `{"version":1,"tests":[{"id","file","name","line"}]}` for the
  selection, a field with no value omitted, never null; standard output is the document alone.
  `--list` is unchanged.
- **A path with a line.** `cargo crucible src/cart.rs:42` runs the test declared on the last
  test line at or above 42 in that file. It is a location only when the path does not exist as
  given and the part before `:N` is a file. A line above the file's first test selects nothing
  and exits 2, naming the line.
- **How a selection runs.** One run per package and target, the names after `--exact`:
  ✓ measured, libtest runs several exact names in one call (`--exact a b`: 2 passed, 1 filtered
  out), and nextest takes them after `--`. Rustdoc's names match nothing under `--exact`
  (`src/lib.rs - three (line 12)`: 0 passed, 1 filtered out) and match as a plain filter, so a
  doctest's goes as a filter; rustdoc splits a Markdown test's on whitespace, so it goes as its
  last word, `N)`, which also selects a test of that document whose line ends in the same
  digits: more, never less.
- ✓ Built: before it, `cargo crucible src/lib.rs:6` ran no test and passed; after it, it runs
  `tests::slow`, declared on line 5, under cargo and nextest; `src/lib.rs:12` runs the doctest
  there, `app/tests/cwd.crucible.md:5` that document's test, and `src/lib.rs:2`, above the
  first test, exits 2. `--list-tests-json` gives `probe/lib::tests::slow` at `src/lib.rs:5`, a
  doctest at its line, a Markdown test at its document's, and Vitest's tests at their file.

### D-046: suites, groups, test ids, file lists and `--todos` select

The owner, 2026-12-08: approved. PHP's selectors (PHP D-016, D-045, D-125), each
resolved to ids (D-045) before the run, so every executor runs the same set.

- **Suites are Cargo's targets and Crucible's own steps.** `--testsuite` and
  `--exclude-testsuite` take `lib`, `bin:<n>`, `test:<n>`, `example:<n>`, `doc`, `md` and each
  report source's name (D-044); exclusion wins; an unknown name is an error; `--list-suites`
  lists them. As PHP D-125, an option that selects Rust tests only, given with a report source
  alone, is an error that names both.
- **A group is an inert attribute.** `#[cfg_attr(any(), crucible(group = "slow"))]`: ✓ measured,
  rustc drops it with no warning, so no proc-macro crate is needed, and Crucible reads it with
  `syn`. A `crucible(...)` on a `mod` applies to every test inside. `--group` and
  `--exclude-group` take comma lists, exclusion winning; `--list-groups` lists them.
- **Ids and files.** `--run-test-id <id>` (repeatable) and `--test-id-filter-file <file>`, one
  id per line with `#` comments; `--test-files-file <file>`, one file per line, absolute or
  relative to the working directory, selecting the tests D-045 places in them.
- **`--todos`.** A todo is a test ignored with a reason starting `todo` or `wip`
  (`#[ignore = "todo: wire the cart"]`; ✓ measured, libtest prints `ignored, todo: wire the
  cart`), or one marked `crucible(todo, assignee = "…", issue = "…")`. `--todos` lists them, and
  `--assignee` and `--issue` narrow the list.
- **A runner's tests are selected by suite.** A runner takes a filter template, not exact
  names (D-044), so `--testsuite vitest` runs Vitest's step and a selection by id runs no
  runner. Without `--testsuite`, a suite exclusion leaves the runners running, and a selector
  of Rust tests only (`--group`, the ids, the files) runs none.
- ✓ Built: before it, each selector was an unknown argument; after it, on a package with a lib,
  an integration test and a doctest, `--testsuite test:api`, `--group slow`, `--run-test-id`,
  `--test-id-filter-file` and `--test-files-file` each run exactly their test, `--exclude-group
  slow` the rest, `--testsuite e2e` names the known suites and exits 2, `--testsuite vitest`
  runs the `vitest` step alone, `--testsuite js` the Markdown's `js` blocks alone, and
  `--testsuite vitest --group db` is refused. `--todos` lists `#[ignore = "todo: …"]` and a
  `crucible(todo, assignee, issue)` test with its file and line.

### D-047: Crucible owns the order, the repeat and the history

The owner, 2026-12-08: approved. PHP D-021 and D-038.

- **Why an executor of its own.** ✓ Measured on Rust 1.100.1 and nextest 0.9.152: libtest's
  `--shuffle-seed` refuses stable ("only accepted on the nightly compiler"), and nextest has no
  order or repeat option, only `--partition` and `--retries`. So an order other than `default`,
  and `--repeat`, run through a third executor beside libtest and nextest (D-012). It builds
  the test binaries with `cargo test --no-run --message-format=json`, then runs each selected
  test as `<binary> --exact <name>` in Crucible's order, one process per test, as nextest does.
- **Orders.** `--order-by default|reverse|random|defects|duration|size`. `random` is a
  Fisher–Yates shuffle over a PRNG in Crucible's own code (splitmix64, no new dependency), so a
  seed defines its permutation; `--random-order-seed N` replays one, and the seed is printed on
  every random run. `size` reads `crucible(size = "small"|"medium"|"large")` (D-046), with
  unsized last.
- **History.** Each run appends each test's outcome and duration to the state Crucible keeps
  (D-010's last-failed run). `defects` scores failures by PHP's severities, each run further
  back counting half, ties going to the shorter test; `duration` runs the fastest first; a test
  that passed on a retry is flaky, counted per test across runs, and listed.
- **`--repeat N`** runs every selected test N times, pass or fail; each run is a test event.
- **The environment is Cargo's.** ✓ Measured: `cargo test` gives a running test `CARGO`,
  `CARGO_MANIFEST_DIR`, `CARGO_MANIFEST_PATH`, every `CARGO_PKG_*` from the manifest and a
  library path of the target's `debug` folder and the toolchain's libraries, in the package's
  directory; nextest gives the same. Crucible's executor sets them from `cargo metadata`.
- **Whose runs the history keeps.** Crucible's executor's and nextest's: ✓ measured, nextest
  names each test's binary and time (`PASS [ 0.016s] (1/2) probe tests::quick`, `TRY 2 PASS`,
  `FLAKY 2/3`), and its binary id names the target (`probe::api` is `test:api`). PHP's history
  keeps eight outcomes per test (`ResultCache::HISTORY_LIMIT`); so does Crucible's. A test that
  passed only on a retry is listed in a `flaky` step with its runs, failing under
  `--fail-on-flaky`.
- ✓ Built: before it, `--order-by`, `--random-order-seed` and `--repeat` were unknown
  arguments; after it, on a probe package, `reverse` and `size` give their orders, seed 7 gives
  the same permutation twice and seed 8 another, `defects` runs the failed test first, the
  skipped next and the rest fastest first, `duration` the 0.3 s test last, `--repeat 2 quick`
  runs `tests::quick` twice and nothing else, and `--retries 1` lists the test that fails once
  as flaky, under Crucible's executor and nextest's, failing the run with `--fail-on-flaky`.
  Crucible's own 243 tests pass run one per process in seed 11's order, in 2.9 s.

### D-048: `--profile` lists the slowest tests with their share of the run

The owner, 2026-12-08: approved. PHP D-087.

- The slowest ten, each with its duration and its share of the total test time; nothing for an
  empty run; retries count as they ran. `--profile=10` is refused.
- **Where the duration comes from.** ✓ Measured: nextest prints each test's time
  (`PASS [0.317s] probe tests::slow`), and libtest's `--report-time` refuses stable. So the
  duration is nextest's, or D-047's executor's own clock. Under the libtest executor,
  `--profile` runs through D-047's executor, and says so.
- **A step, as `flaky` is.** The list is a passing `profile` step, so every format carries it.
  An ignored test ran nothing and is left out.
- ✓ Built: before it, `--profile` was an unknown argument; after it, on the probe package, the
  0.3 s test heads the list at 97.7% under nextest and 99.4% under Crucible's executor, whose
  executor line reads `crucible (order=default, profile)`, the ignored tests left out;
  `--profile=10` is refused; on Crucible's own suite it names the event-stream test, 0.486 s,
  9.1%.

### D-049: TeamCity, testdox and the OTR log are readers of the same events

The owner, 2026-12-08: approved. PHP D-100, D-102, D-164 and D-175, as further readers
of the report and event stream (D-007).

- `--teamcity` replaces the progress output with TeamCity service messages: a `flowId` on
  every message, a suite per file, `locationHint` from D-045's file and line, and `testCount`
  at the start.
- `--testdox` replaces it with the documentation view; `--testdox-text`, `--testdox-html` and
  `--testdox-summary` write files. A test's sentence is its name with underscores made spaces,
  under its module, as PHP prettifies a method.
- `--log-otr <file>` writes an Open Test Reporting event log in the core schema.
- **Readers of the event log.** The event log feeds each reader as it writes its targets, so
  the three see the same events as `--log-events-json`. A test is grouped under its file where
  the catalog knows it (D-045), as PHP groups by file, else its module. Crucible observes a
  test when it finishes, so a TeamCity test starts and finishes together, with no duration and
  no failure text, and an OTR test's `started` and `finished` share a time. `--teamcity` and
  `--testdox` replace the printed report too; `--report` files are still written.
- ✓ Built: before it, the six options were unknown arguments; after it, on the probe package,
  `--teamcity` gives a suite per file with each test's `locationHint` (`file://src/lib.rs:5`)
  under cargo, `--testdox` lists `src/lib.rs` and `tests/api.rs` with `[x]` and `[ ]`, the OTR
  log parses as XML with as many `started` as `finished`, and the HTML page's badge reads FLAKY
  for a run whose `flaky` step names a test.

### D-050: report formats, subscribers and progress views are process plugins

The owner, 2026-12-08: approved. PHP D-098, over the process contract of D-018, not a
Rust trait: a plugin is a program in any language, as a check is.

- `[package.metadata.crucible.plugins.<name>]` with `kind` and `argv`:
  - a `subscriber` gets the live event stream (D-034) on standard input;
  - a `report-format` gets the finished report's JSON on standard input and writes the file
    `{output}` names, selected with `--report <name>=<file>`;
  - a `progress-view` gets the live event stream, and its standard output replaces Crucible's
    progress, selected with `--view <name>`.
  Crucible's own formats and views register the same way, so a plugin with the same name
  replaces one.
- `cargo crucible extensions` lists every check, runner and plugin, with whether its program is
  found and what is missing; `--key <name>` shows one.
- **Subscribers are chosen, as PHP's are.** PHP takes `--subscriber`, repeatable; so does this.
  A subscriber's standard output is discarded, so it cannot mix into the report, and a view's is
  Crucible's. Both are fed `--log-events-json`'s lines, and closed and waited for at the end.
- **A name is resolved when the plugins are read.** `--report` and `--view` parse any name, and
  the table is read only when a name is given; a name of Crucible's own still works where there
  is no Cargo project, and an unknown one is refused before the run.
- ✓ Built: before it, `--report html=x.html` was refused as an unknown format and `--view dots`
  as an invalid value; after it, on a copy of the probe package, a Python report format wrote its
  page from the report's JSON, a subscriber read 9 events, as many lines as `--log-events-json`
  wrote, a shell view printed a dot per test in place of the progress, a plugin named `junit`
  replaced Crucible's, and `extensions` listed a missing program as `missing: no-such-program`;
  an unknown report, view or subscriber is refused, and `--doctor --report json=…` still writes
  outside a Cargo project.

### D-051: the coverage XML report, and path coverage where the toolchain has it

The owner, 2026-12-08: approved. PHP's `--coverage-xml` and `--path-coverage`.

- `--coverage-xml <dir>` writes PHPUnit's coverage XML (`index.xml` and a file per source),
  from llvm-cov's lines and `syn`'s structure, as Clover is (D-039).
- `--path-coverage`: llvm-cov has no path coverage. Its nearest is MC/DC on nightly. To be
  measured before code: whether cargo-llvm-cov 0.9.4 reports MC/DC on the nightly here. If it
  does, `--path-coverage` is that, on the toolchain that has it, as branch coverage is (D-036);
  if it does not, the entry comes back to the owner.
- **Measured, 2026-12-08: it does not.** On rustc 1.102.0-nightly (2026-12-07),
  `cargo +nightly llvm-cov --mcdc` fails to compile: `incorrect value mcdc for unstable option
  coverage-options - block | branch | condition was expected`. The nearest left is `condition`:
  on `if a && b`, it reports each operand as a branch (`b`'s False never taken), which is
  condition coverage, not paths. `--path-coverage` is not built and is back with the owner.
- **Rechecked, 2026-12-09: still absent.** rustc 1.102.0-nightly (2026-12-08), the newest
  nightly here, still rejects `-Z coverage-options=mcdc` with `block | branch | condition was
  expected`; rustc's 2026 MC/DC goal has not landed. No path instrumentation exists to read, so
  path coverage remains the one gap with PHP's `--path-coverage`.
- **The owner, 2026-12-10: "lets go syn".** rustc removed MC/DC in August 2025 as a burden to
  maintain (rust-lang/rust#144999), and MC/DC is not paths anyway. Crucible measures paths itself,
  from the source through `syn`, as Xdebug measures PHP's from the opcodes: D-060.
- **The XML report has no classes.** Every `fn` is a `<function>`, as PHPUnit's schema has for
  a free function, so `methods` and `classes` are 0, as Clover's `classes` is. A function's
  signature is its visibility unless public, then its name. llvm-cov counts no test per line,
  so a ran line carries its count and no `<covered by>`, as PHP writes a line no recorded test
  reached. The source is tokens per line, lossless, under PHP's token names where one fits;
  `<build>` names Rust and llvm-cov where PHP names PHP and its driver. The document names are
  PHP's, the SHA-1 of the relative path, with no dependency added.
- ✓ Built: before it, `--coverage-xml` was an unknown argument; after it, on the probe package,
  `index.xml` and one document parse as XML, the totals read 40.00% (2 of 5), as the coverage
  step does, the names and hashes equal Python's `hashlib.sha1`, and the tokens rebuild
  `src/lib.rs` byte for byte.

### D-052: an interrupted mutation run resumes

The owner, 2026-12-08: approved. PHP's resumed `mutate`.

- cargo-mutants 27.1.0 has `--iterate`, "skip mutants that were caught in previous runs".
  Crucible passes it when an earlier run's output is there, so a rerun tests what was not yet
  caught. To be measured before code: that an interrupted run leaves an output `--iterate`
  reads, and that an edited source file makes its mutants run again, as PHP re-judges a mutant
  whose covering files changed. If either does not hold, the entry comes back to the owner.
- **Measured, 2026-12-08: the first holds, the second does not.** On a package of 15 mutants
  whose tests take 0.8 s each, a run sent SIGINT after 3 were caught left `caught.txt` with 3;
  `--iterate` then logged "excludes 3 previously caught or unviable mutants" and tested 12, and
  `previously_caught.txt` gathers every run's, so a third run excluded 15. Then `double`'s body
  was edited from `a * 2` to `2 * a`, and next its test: `--iterate` still excluded 15 and tested
  none. cargo-mutants knows a caught mutant by its name and place, not by the source it covers,
  so an edited file's mutants are not judged again.
- **Built, 2026-12-09: resuming is conservative.** Crucible passes `--iterate` only when the
  inputs cargo-mutants reads are unchanged: a content digest of every `.rs` and `.toml` file and
  `Cargo.lock` in the workspace, plus the `--changed` diff. The digest is written before the
  run, so an interrupted run leaves it. The run's `outcomes.json` is copied aside before the
  next run replaces it, and the mutants `--iterate` skipped are added back to this run's score;
  a failed baseline is not a resumed run and is not merged. If any source or test changed, or
  the diff changed, every mutant runs again: cargo-mutants cannot rerun only an edited file's
  mutants, and a conservative full run still gives PHP's verdict.
- **Measured, 2026-12-09.** On a package of 5 mutants (4 caught, 1 missed), the first run tested
  5; an unchanged rerun logged "Iteration excludes 4 previously caught or unviable mutants",
  tested 1 and wrote only that mutant's outcomes, and Crucible still printed `MSI 80.0% over 5
  covered mutants (4 caught, 0 timed out, 1 missed)`. Editing a test changed the digest and the
  next run tested 5 again; editing `double`'s body did the same. An interrupted run left
  `outcomes.json` with the mutants it had finished, and the rerun merged them the same way.

### D-053: `--init` and `manual`

The owner, 2026-12-08: approved. PHP's `--init` and `manual`.

- `cargo crucible --init` writes a starter `[package.metadata.crucible]` table, or the
  workspace's, into `Cargo.toml`, keeping its comments and layout. It refuses, exit 1, when
  the table is already there.
- `cargo crucible manual` (and `--manual`) prints MANUAL.md, built into the binary.
- **Appended, not rewritten.** There is no TOML editor among the dependencies; the starter is
  appended after the manifest's last byte, so nothing above it moves. Whether the table is there
  is `cargo metadata`'s answer, so a dotted key or an inline table counts too. The starter is
  the empty table and a commented check: a check that ran would fail where its tool is missing.
  Not PHP's prompts: the entry asks for no question, and a Cargo project has no test or source
  directory to ask for.
- **The manual ships in the crate.** `crates/cargo-crucible/MANUAL.md` links to the root's, and
  `cargo package` copies the file the link names.
- ✓ Built: before it, `--init` was an unknown argument; after it, on a new package with a
  trailing comment, `diff` shows only the appended lines, `cargo metadata` reads
  `{"crucible": {}}`, a second `--init` exits 1, a virtual workspace gets its own table, the run
  still passes; `cargo crucible manual` and `--manual` print MANUAL.md byte for byte, and the
  packaged crate carries it, identical, and builds.

### D-054: the history keeps Cargo's runs

The owner, 2026-12-08: approved. PHP D-021 and D-038, the part D-047 left out.

- **Why libtest alone cannot name a test.** Under Cargo, libtest prints each result as
  `test tests::quick ... ok`, with no package and no target; two targets may hold the same
  libtest name. Cargo prints `Running unittests src/lib.rs (target/debug/deps/history-…)` and
  `Doc-tests history` to stderr, one line per binary it starts.
- **How a result is named.** After a Cargo run, Crucible builds the run's packages with
  `cargo test --no-run --message-format=json-render-diagnostics`; a whole-package run is up to
  date and compiles nothing, a selection by id may build that package's other targets, and the
  artifacts name each executable's package, target and path. The k-th
  `Running` or `Doc-tests` line and the k-th `running N tests` section of stdout pair in order;
  an artifact's path gives the section's id, `<package>/<target>::<name>` (D-045). When the two
  counts differ, nothing is recorded, rather than a result under another test's id; a binary no
  artifact names is skipped, and the others still record.
- **Only results, not failure output.** A failing section prints the tests' own output after
  `failures:`, which may contain a line that looks like `test … ok`; the reader stops at
  `failures:`.
- **No time.** libtest on stable prints no per-test time, so an outcome from a Cargo run keeps
  the last duration known from nextest or Crucible's executor (D-047) instead of forgetting it.
- ✓ Built: before it, a Cargo run wrote no history; after it, on a probe package with a library,
  an integration test and a doctest, `target/crucible/history.json` holds
  `probe-app/lib::tests::quick`, `…::later` (skipped), `…::broken` (failed),
  `probe-app/test:api::outside` and `probe-app/doc::src/lib.rs - add (line 5)`, and
  `--order-by defects` then runs `broken` first and `later` second. Before it, `--order-by
  defects` after a Cargo run saw no outcome at all.

### D-055: condition coverage, where the toolchain has it

Built with v0.1.7; this entry records it. D-051 left `condition` as the nearest measure rustc has
to paths: on `if a && b` it reports each operand as a branch of its own. `--coverage-condition`
collects it.

- **The run.** The instrumented run gets `RUSTFLAGS=-Z coverage-options=condition`, appended to
  any `RUSTFLAGS` already set, and no `--branch`: cargo-llvm-cov's `--branch` sets
  `-Z coverage-options=branch`, which would replace `condition`. Each report still gets
  `--branch`, so it renders the outcomes the run collected.
- **The toolchain** is branch coverage's (D-036): the default one when it is a nightly,
  `+nightly` when rustup has one, otherwise the step names the install command.
- **The step's detail** names the outcomes as conditions, `lines 80.00% (4/5), conditions
  75.00% (3/4)`; `--min` stays a line floor.
- **Not path coverage.** A condition is one operand's outcome, not a route through a function;
  `--path-coverage` stays with the owner (D-051).
- ✓ Built: `condition_coverage_instruments_conditions_but_reports_branches` pins the run, the
  report and the flags; `condition_totals_are_named_conditions` pins the detail. Not measured
  here: this machine's Rust comes from Homebrew, with no nightly toolchain.

### D-056: the coverage documents follow PHP's D-217

The owner, 2026-12-10: "do all of them". PHP Crucible's D-217 changed three things D-039 and
D-040 copied from it, and none of the three was a PHP defect, so Rust follows.

- **A covered method ran whole.** `coveredmethods` counts a method whose every measured line
  ran; a method entered and run in part is not covered. Its row's `count` still says whether it
  was entered, so a reader of the rows sees every method that ran. `coveredelements` is the
  covered statements plus those methods. D-039's rule, any line of its span, was PHP's before
  D-217. The coverage XML's `tested` is unchanged: PHP's index still counts a method with any
  line run.
- **One number rule.** A CRAP index and a coverage percentage print to two places, then lose
  the trailing zeros and a bare point: `1`, `50`, `37.5`. The two places are `format!("{:.2}")`,
  which rounds the binary value once and an exact half to the even digit, as PHP's `sprintf`
  does, so 26.125 prints `26.12` in Clover and Crap4J alike. D-040 rounded a half up through
  `round()` because PHP's Clover and Crap4J then disagreed; PHP now has one rule, and it is this
  one. The coverage XML's totals keep two places with their zeros, as PHP's `sprintf('%01.2F')`
  prints them, without the earlier `round()`.
- **Crap4J's `<project/>` is empty.** D-040 wrote the root's path there; PHP writes nothing.
- ✓ Built: `clover.rs` tests pin each rule: the fixture's `classify`, entered and run 6 of 7
  lines, keeps `count="1"` and leaves `coveredmethods` at 4 of 7; `report_number` prints
  `26.12` for 26.125 and `4.12` for 4.125; both documents print `crap="26.12"`.

### D-057: a run that ran no test fails, as in PHP

The owner, 2026-12-10: "do all of them". D-033 said a run that selects no test passes "as it does
in PHP". It does not: PHP Crucible prints `No tests found.` and exits 1, and its
`--do-not-fail-on-empty-test-suite` is what a project with an optional suite passes. The only
empty run PHP passes is a change that affects no test, `No tests are affected`; in Rust a change
outside every package runs the whole workspace (`--changed`), so that run is never empty.

- **The default fails.** When the tests, the doctests and the Markdown tests together ran none,
  the run gets a failed `empty-test-suite` step whose detail names the way out. A selected
  package without tests is not an empty run while another selected package has one; the count is
  the run's, not each package's.
- **`--no-fail-on-empty-test-suite` passes it**, with `--do-not-fail-on-empty-test-suite` as its
  alias, PHP's two spellings. `--fail-on-empty-test-suite` stays and says the default. The two
  conflict, as in PHP; the negation wins over `--fail-on-all-issues`, which then means everything
  but that, as PHP's `CliOptions` reads it.
- **Nextest still gets `--no-tests pass`.** Nextest's own exit 4 would fail a package with no
  tests before Crucible counts the run; Crucible's step decides instead.
- ✓ Built: `an_empty_run_fails_unless_told_to_pass` pins the default, both spellings, the
  override of `--fail-on-all-issues` and the conflict.

### D-058: HELP.md is held to the parser

The owner, 2026-12-10: "do all of them". PHP's `DocumentedOptionsTest` reads every option out of
the parser and fails when HELP.md misses one or documents one the parser rejects. Rust had no
such test, and HELP.md had drifted.

- **What is compared.** The first cell of each row of HELP.md's `## Options` table: each code span
  that starts with `--`, cut at a space, `[` or `=`. Against it, each argument's long name from
  clap's `Command::get_arguments()`, and its visible aliases.
- **Both ways.** A long name with no row fails; a row whose name is neither a long name nor a
  visible alias fails. A visible alias need not have a row: `--dirty` is named in `--changed`'s.
- ✓ Built: run against HELP.md as it was, the test named `--coverage-condition`, `--assignee`
  and `--issue`, which had no row, and the new `--no-fail-on-empty-test-suite`. Each now has one.

### D-059: a configuration that cannot be read refuses the run before its tests

PHP Crucible refuses a configuration it cannot read before any test runs, and exits 2 (its
D-219). Rust exited 2 too, but only after the tests: the configured checks were read from Cargo
metadata at the end of the run. Measured 2026-12-10 on a `Cargo.toml` that does not parse and on
`checks = 5` in `[package.metadata.crucible]`: the tests ran, then the `config` error came.

- **The checks are read first.** The run reads `[*.metadata.crucible.checks]` before it selects
  or runs anything. A metadata that cannot be read, or a check that is invalid (not a table, an
  empty name or argv, a zero timeout, a `working_dir` outside the root or missing), records the
  `config` error step and ends the run there; the report holds that step alone, and the exit is 2.
- **What was read is what runs.** The checks loaded at the start are the ones run at the end;
  metadata is not read twice.
- ✓ Built: `an_unreadable_configuration_refuses_the_run_before_its_tests` runs the whole report
  on a check whose `working_dir` is missing, and gets the `config` step alone and exit 2. Measured
  after it on the same two crates: each reports only `config`, and exits 2.

### D-060: path coverage is Crucible's own, read with `syn` and recorded in a copy

The owner, 2026-12-10: "lets go syn" (D-051). PHP's `--path-coverage` is Xdebug's: every route
through a function's blocks, each recorded call matched against them. rustc has no such
instrumentation, so Crucible builds the measure from three prior works, taking only the piece
each has:

- **Xdebug's semantics** (`src/coverage/branch_info.c`): a static path never repeats an edge, so
  a loop is skipped or taken once around, and an exit ends the path (`xdebug_branch_find_path`).
  At run time an edge already taken adds nothing (`xdebug_branch_info_mark_reached`), and a call
  whose route is not a known path is ignored (`xdebug_branch_info_mark_end_of_function_reached`).
- **Ball and Larus's count** (LLVM 3.0's `lib/Analysis/PathNumbering.cpp`,
  `calculatePathNumbers`): a node's paths are its successors' summed, so the total needs no list.
  Over the syntax that is: a sequence multiplies, a decision adds its arms.
- **Istanbul's insertion points**, as `swc-plugin-coverage-instrument` writes them
  (`instrumentation_visitor.rs`, `visit_mut_if_stmt`; `logical_expr_visitor.rs`): a counter
  first in each arm's block, an `else` written to hold one when there is none, and each logical
  operand wrapped.

**What a path is.** One arm at each decision: `if` (an `else if` is the next decision on the
false arm), each `match` arm, `let … else` matched or not, the left operand of `&&` and `||`
true or false, `?` continuing or returning. A loop is entered or skipped (`loop` cannot be
skipped); `break` and `continue` leave it, since a path goes around once. `return`, and the
macros that end a function (`panic!`, `unreachable!`, `todo!`, `unimplemented!`, `bail!`), end
the path. The count includes routes no input can take, as Xdebug's does: `if a && b` has 4.

**Where Crucible's engine is its own, and why:**

- **A loop's later iterations are muted, not mismatched.** Xdebug drops a call whose later
  iterations take an edge the first did not; Crucible records the first iteration's route and
  mutes the rest. Every counted path is still a route the call ran, and a loop whose iterations
  differ is no longer never covered.
- **No cap.** Xdebug stops listing at 4096 paths (`XDEBUG_MAX_PATHS`), so a large function's
  total depends on its search order. The Ball–Larus count needs no list; it saturates at the
  largest `u128`.
- **What is not walked.** A closure, an async, const or try block is code of its own; a loop's
  condition is not a decision, only entering the body is; a match guard is part of choosing its
  arm; in a let chain only the first operand is walked, since a `let` cannot be wrapped to
  record its outcome. A macro's body is not seen. Test code (`#[test]`, `#[cfg(test)]`), `const
  fn`, proc-macro and `#![no_std]` packages are not measured, and a function llvm-cov measured
  no line of is not counted, as Clover does not count it (D-039).

**How it runs.** The coverage step runs llvm-cov as before. Then Crucible copies the workspace
into `<target>/crucible-paths/tree` (no `target`, no hidden directory but `.cargo`), writes
each function's recorder and arm calls as text edits, so lines and comments stay as written,
appends the recorder module to each library and binary root, and runs `cargo test --workspace
--tests` there with `--cap-lints=allow` and its own target directory. Each distinct call is a
line, `src/lib.rs:12\t0=0,2=1`, in `paths.txt`. The step detail adds `paths 50.00% (8/16)`,
printed as the other totals are, left out when there are no paths, as PHP leaves it out.

- ✓ Built: `hand_counted_functions_have_their_paths` holds 15 functions counted by hand.
  The pilot crate's six functions, counted by hand at 16 paths with 8 covered by its tests,
  measured `paths 50.00% (8/16)`, and each function's recorded calls are the ones counted.
- Measured on Crucible's own workspace, 2026-12-10: the instrumented copy built and its tests
  passed; `lines 79.94% (11542/14438), paths 0.00% (898/16430739697)`. Of 505 functions in
  `src`, the median has 3 paths and 5 have more than 4096; `run` alone has 15,483,133,282,
  94% of the total. Under Xdebug's cap the same code would total 36,708. The exact count
  stands: it says `run` is one very large function, which the cap would hide.

### D-061: a rustc without llvm-tools gets the LLVM tools of its own LLVM version

cargo-llvm-cov reads the profiles with the `llvm-cov` and `llvm-profdata` in rustc's sysroot,
`lib/rustlib/<host>/bin`, which rustup's `llvm-tools-preview` installs, or with the ones
`LLVM_COV` and `LLVM_PROFDATA` name. Homebrew's `rust` has no rustup and no llvm-tools: its
sysroot's `bin` holds `rust-objcopy` alone. Measured 2026-12-10 on rustc 1.100.1 (Homebrew), the
coverage step failed with `failed to find llvm-tools-preview, please install llvm-tools-preview,
or set LLVM_COV and LLVM_PROFDATA environment variables`, and nothing told the user which tools
would do.

When the sysroot has no `llvm-cov` and neither variable is set, Crucible looks for a directory
holding both tools, on macOS and Linux alike:

- the PATH;
- Homebrew's `llvm`, which is not on the PATH: `$HOMEBREW_PREFIX/opt/llvm/bin`, then the
  prefixes of Apple silicon (`/opt/homebrew`), Intel (`/usr/local`) and Linux
  (`/home/linuxbrew/.linuxbrew`);
- Debian's and Ubuntu's `/usr/lib/llvm-23/bin`, since their PATH holds `llvm-cov-23` and not
  `llvm-cov`, and Fedora's `/usr/lib64/llvm23/bin`, with rustc's major version in the name.

It takes the first whose `llvm-cov --version` names the LLVM major version `rustc -vV` names, and
passes both tools to every llvm-cov call. A pair of another major version is not
taken, since only the same version was measured. Nothing found leaves cargo-llvm-cov's own error.
A variable the user set is used as it is. A `+nightly` toolchain comes from rustup, whose install
command already names `llvm-tools-preview`, so it is not searched for.

- ✓ Built: `llvm_cov_gets_the_llvm_tools_of_rustcs_llvm` takes Homebrew's `llvm` 23.1.7 for
  rustc's LLVM 23.1.7 and passes over a 22.1.0. Measured on the pilot crate with no variable
  set: `lines 84.84% (28/33), paths 50.00% (8/16)`, where the same run failed before.
  `llvm_tools_are_looked_for_where_macos_and_linux_put_them` holds the search order. No Linux
  machine was at hand: the Linux directories are held by that test only, not by a run.

### D-062: one tool for PHP and Rust, six crates over one lib

Crucible 1.0 runs a PHP project's tests and a Rust project's tests with one binary. The PHP
side ships its own PHP runner, built in, with no PHP Crucible, PHPUnit or Pest underneath (D-064);
the Rust side is cargo-crucible 0.1.8, taken in as it was. What is not a language's is one lib
both sides call, so a rule, an event, a report format or a plugin is written once and means the
same on either side.

| Crate | Job |
|---|---|
| `crucible-rules` | The rules, data only, from `rules.json` built in: outcomes, history, orders, sizes, exit codes, the event envelope |
| `crucible-events` | The live event stream, one JSON object per line, written and read |
| `crucible-report` | The run report and its formats; TeamCity, testdox and the Open Test Reporting log; the process plugins; the Clover, OpenClover, Crap4J and coverage XML documents, fed a language's structure |
| `crucible-php` | The PHP side: the runner, built in, and the discovery of `.crucible.md` files |
| `crucible-rust` | The Rust side: cargo, nextest, llvm-cov, cargo-mutants, `syn`, the Laravel for Rust pass |
| `cargo-crucible` | The command (D-063) and the PHP side's run around the runner |

Nothing moved into the lib that changes either side. The Rust side was held to cargo-crucible
0.1.8 after every step by 42 golden runs (`golden/rust`): a probe project run once per option,
each run's exit code, stdout, stderr and every file it writes, masked only for what differs
between two runs of one binary (durations, process and thread ids, timestamps, the work folder).
Two runs of 0.1.8 are identical; every step's run was identical to them. At 1.0.0 the expected
files were recorded again, and their diff was the version string alone: `0.1.8` became `1.0.0`
in 6 lines of 4 runs: the event stream's `run:start` (in `event-logs`, `repeat` and
`subscriber`), the verbose event log's first line, the Open Test Reporting log's comment and the
coverage XML's `build`. Two masks were added for CI, whose runner is another machine in
another folder: the OTR log's `hostName`, and the run of `../` llvm-cov's HTML writes to climb
from the work folder to the root, as deep as that folder is. The same run in folders of two
depths then writes the same bytes.

What stays a side's: the Rust side's test catalog, cargo and nextest, package selection from git
and `cargo metadata`, coverage through llvm-cov, mutation through cargo-mutants, path coverage, the
Laravel for Rust pass, `--doctor`, `--init`, `--watch` and the live views; the PHP side's runner,
its class-graph selection, Xdebug or pcov coverage, the browser and Vitest tiers and its checks.
`cargo cpd` over the crates finds 0 clones.

Supersedes D-020's "one published package": `cargo-crucible` is still the one you install, and it
depends on the five libs, published beside it.

### D-063: one command, `cargo-crucible`; the project names the side

One binary, `cargo-crucible`, so `cargo crucible` keeps working as it did on 0.1.8.

- `cargo crucible ...` is always the Rust side. Cargo runs it as `cargo-crucible crucible ...`,
  and the `crucible` argument says so.
- The bare `cargo-crucible ...` reads its project, the root the PHP side takes (`--root DIR`, else
  the working directory): a root `crucible.md` or `composer.json` is PHP's; a root with only a
  `Cargo.toml` is Rust's; a root with neither is PHP's.

A project holding both, a Rust tool shipped with a Composer package or a PHP application being
moved to Rust, runs each side by asking for it: `cargo crucible` for the Rust tests,
`cargo-crucible` (or `cargo-crucible --root app`) for the PHP ones. Both write the same event
stream, the same report formats and the same exit codes (D-075), so one CI job can run both and
read them the same way.

Rejected: a second name for the PHP side. Two names would be two tools to install, document and
keep in step; the project already says which side it is.

### D-064: the PHP side runs its own runner, and a test speaks Crucible

The PHP side ships its PHP runner inside the binary, written out to a temporary folder by its
fingerprint and run by the project's `php` (`--php BIN`), one process per test file, `--jobs` at
once, the largest files first. No PHP Crucible, PHPUnit or Pest is installed or called.

A test file is Markdown, `*.crucible.md`, its code the `php` fences; prose runs as blank lines,
so an error's line number is the Markdown's. A folder's `crucible.md` is its scope, read before
every test file beneath it. The API is Crucible's: `it`, `test`, `describe`, `beforeEach`,
`afterEach`, `beforeAll`, `afterAll`, `uses`, `pest`, `dataset`, `expect`, `arch`, `alone`, and
after a test `->with()`, `->throws()`, `->skip()`, `->group()`, `->depends()`. A test written for
Pest is read as Pest means it; a new feature takes Crucible's shape, and is judged by Crucible's
promises, never by what PHPUnit or Pest do.

What a test ends as is the rules' (`crucible-rules`): pass, fail, error, skip, risky. A test that
returned without asserting is risky. Measured on a Laravel application's suite of 113 files and
2,261 tests: every one passes on the PHP side, as on PHP Crucible.

### D-065: the PHPUnit names exist only when the run declares them

Laravel's TestCase extends `PHPUnit\Framework\TestCase`, and Laravel and the packages a project
installs assert through `PHPUnit\Framework\Assert` and subclass its `Constraint`: code the project
cannot edit. A run that declares `phpunit` gets the runner's own classes under those names, aliased
before the bootstrap: `TestCase`, `Assert`, `AssertionFailedError`, `ExpectationFailedException`,
`Exception`, `Constraint\Constraint`, `Constraint\LogicalNot`, and for Laravel's ArraySubset
`SebastianBergmann\Comparator\ComparisonFailure` and `SebastianBergmann\Exporter\Exporter`. Their
signatures are those of the PHPUnit version Laravel names, and they hold what those callers call
and no more.

- A declaration is the run's, never inferred from what the project installs.
- Undeclared, no name is aliased, and an error that missed one says which declaration answers it.
- A name already loaded before the aliases refuses the run, so no process answers half of them.

They are no way to write a test; they shrink as a project stops calling them. `crates/php/tests/
oracle.rs` holds them to the real Laravel and its packages, ignored by name without the oracle.

### D-066: the root `crucible.md` declares the run (superseded by D-095)

The project's root `crucible.md` holds the run's declarations: one `json` fence, the prose around
it saying why. Nothing is inferred from what the project installs: without the document, or
without the fence, a run declares nothing. The run's first line and its `run:start` event say what
it declared.

The keys: `bootstrap`, `declare`, `source`, `ini`, `environment`, `coverage`, `checks`, `impact`,
`vitest`, `browser`, `plugins`. A key the PHP side does not know, a second fence, or a bootstrap
that is not there refuses the run, so a misspelled declaration never passes as none.

### D-067: the browser tier drives the project's own Playwright

A browser test drives Chromium through the project's Playwright, `playwright run-driver` from its
`node_modules`, over the driver's stdio channel, with a client of Crucible's own and no Rust
Playwright crate. The binary owns the address the pages load from and forwards each page request
to the runner of the test that opened it, which answers it with the declared handler in the test's
own process, where its routes and fakes live.

One driver and one Chromium serve the run, started at the first visit. Each file has its own
address on 127.0.0.1 and a browser context per visit, closed when its test ends; a failing test's
last page is saved under `tests/Browser/Screenshots` first. The `Page` the runner gives a test is a
thin forwarder: the waiting and settling, Crucible's selector grammar, the 5 s wait budget and the
quiet-network wait are the binary's. On the Laravel application of D-064, 40 browser files, 230
tests pass in 51.90 s with its 12 checks; PHP Crucible with `--parallel 4` took 58.92 s.

### D-068: a test states what it waits for

- A heading that starts with `Step` makes a step of the tests under it. Its tests run once every
  test of the step above passed; otherwise they are skipped, naming that step. Steps share what
  they make through the file's one scope.
- `alone()` makes a file run while no other file runs: the runner asks the binary
  (`suite:alone`) and waits.
- `expect(fn () => ...)->eventually(seconds)->matcher(...)` asks the matcher again, reading the
  closure anew, until it holds or the time runs out, then fails with the last answer; the wait
  between tries grows from 1 ms to 100 ms.
- `eventually(seconds, changes: $path)` sleeps until the path changes: the runner asks the binary
  (`test:watch`, `test:wait`), which watches the path and its folder with kqueue on macOS and
  inotify on Linux. Elsewhere, or with no binary to answer, the runner waits on its own clock.
  Measured: a record renamed in after 300 ms is seen in 3 tries, 358 ms; on the clock, 10 tries,
  384 ms.

### D-069: selection, coverage and the cache are PHP's D-036 and D-041, in the published formats

`--filter`, `--changed[=REF]`, `--related FILE` and `--coverage` read as PHP Crucible's manual
reads them. A test file runs when what it reaches holds a change: the files its class names lead
to through Composer's loaders (`runner/impact.php`), and the files a coverage run saw its tests
execute. A deleted file, `composer.json`, `composer.lock`, the root `crucible.md`, the bootstrap or
a declared `environment` file runs everything, and the run says why; a declared `impact` rule maps
a folder the graph cannot see (stylesheets, components) to the tests it selects; any other change
no graph reaches is named and selects nothing.

`--coverage` opens one Xdebug or pcov window per test and writes `coverage-lines.json` and
`coverage-map.json` (PHP's `spec/cache-formats.md`, version 2), the map a union, so a filtered run
never shrinks it. A score is floored at two places; a declared target under its floor fails the
run; a runner that leaves no coverage fails it. The line Xdebug reports past a file's last line is
not counted (PHP's D-223).

What the PHP side keeps lives under `.crucible.cache`, PHP Crucible's folder, in its published
formats, with `manifest.json` naming the writer. A manifest another writer left removes what it
lists before the run reads any of it, and the run says so, so the two tools can take turns in one
project without either trusting the other's artifacts. `results.json`, the result cache, is kept
in the rules' words, outside the manifest.

### D-070: the JavaScript tier is the project's Vitest, folded into the run (superseded by D-097)

PHP's D-079, D-080 and D-125. A root `crucible.md` that declares `vitest` runs the project's
`node_modules/.bin/vitest`, or the `binary` named, a runner that speaks its command line, with
`run --reporter=json`; each result is a test of the run, `<file>::<full name>`, sharing the report
and the exit code with the PHP tests. `--filter` reaches it as `--testNamePattern`; `--changed`
and `--related` hand the changed modules to `vitest related`, and a deletion or a change to what
configures the suite runs it whole. A Vitest that cannot start, writes no report, or exits
non-zero with no failing test is a test that did not pass.

### D-071: the checks a run declares run before its tests

PHP's D-072, D-078 and D-204. The root `crucible.md` declares checks by name, each naming its
tool: `command` (exit 0 passes; an optional `timeout` kills it and errors), `phpstan` (the
project's PHPStan with that configuration must find nothing), `phpcpd` (the project's phpcpd-next
over the paths must find exactly `clones`, so a clone removed is noticed as one added is). They run
at once, before the tests, in every run; their `check:finish` events lead the stream; one that does
not pass fails the run. A check never judges itself: it presents facts, and Crucible holds them to
the one requirement its tool has.

### D-072: `--observe-types` holds the phpdocs to what the tests passed

PHP's D-163. Each runner loads the declared source with probes in it and writes what each function
was called with and returned; the run merges them into `observed-types.json` (version 1) and fails
on a phpdoc a call contradicts, naming the value. The phpdoc types are read with `toMatchShape`'s
grammar, widened to PHPStan's (`&`, `T[]`, `class-string<T>`, `iterable<…>`). On the Laravel
application of D-064 it read 1,161 functions and found four contradictions, all real.

### D-073: the inline dialect

PHP's D-014 and D-035. A `.php` file under a declared `source` folder that carries `#[Check` or a
`@crucible` line is a test file: each documented function or method is one test, its checks or
doctests the rows, with PHP Crucible's ids. As in PHP Crucible, an enum's are not read.

### D-074: a project's own matchers

`expect()->extend(name, fn)` adds a matcher, `$this` the expectation inside it; `not` refuses to
turn an extended matcher around, so its opposite is a matcher of its own. A project's scope
`crucible.md` is where its matchers live, read by every test beneath it. `->json()` after
`expect()` is Pest's own: the value is a JSON string, and what it decodes to is expected next.

### D-075: what both sides share, and how each speaks it

- **The rules** (`crucible-rules`): outcomes and their severities, the history (8 runs kept, each
  older one worth half), the orders (`default`, `defects`, `duration`, `random`, `reverse`,
  `size`), sizes and the exit codes 0, 1 and 2.
- **The event stream** (`crucible-events`): version 1, the envelope `ver`, `event`, `ts`, `seq`;
  `ts` RFC 3339 with microseconds.
- **The report** (`crucible-report`): `human`, `agent`, `json`, `markdown`, `junit`, `sarif`,
  `ndjson`, `pdf`, each check a step and the tests one; the report names its tool, and both sides
  name the published one, `cargo-crucible`, with this repository's address.
- **The readers**: TeamCity, testdox (text, HTML, summary) and the Open Test Reporting log.
- **The plugins**: report formats, subscribers and progress views as processes; the Rust side
  reads them from Cargo metadata, the PHP side from the root `crucible.md`'s `plugins`.
- **The history**: one store, in each side's words. The Rust side keeps
  `target/crucible/history.json`; the PHP side `.crucible.cache/results.json`.

The PHP side's `--order-by` takes the orders over its files, and refuses `size`, which PHP tests
do not declare.

### D-076: an Xdebug loaded in another mode is switched to coverage

The PHP side asks `php` for a coverage driver in order: one it loads already in coverage mode;
then coverage mode for an Xdebug its php.ini loads in another mode (`develop`, `debug`); then
Xdebug loaded by name, then pcov by name. Before 1.0 the second candidate was missing, so an
Xdebug already loaded in `develop` mode was loaded a second time by name, and every runner printed
`Cannot load Xdebug - it was already loaded`. Measured on PHP 8.5.13 with Xdebug 3.5.3 in
`develop` mode: `-d xdebug.mode=coverage` alone gives coverage, with no warning.

### D-077: the PHP side runs on PHP 8.4, 8.5 and 8.6

The floor is PHP 8.4 and the newest is 8.6, the three versions measured. PHP 8.3 is not one:
the packages a PHP project tests with have left it. phpcpd-next requires PHP 8.4 or newer in every
release, and Composer resolves Laravel 13.46.0 to Symfony 8.2, which needs 8.4.1, unless told the platform
is 8.3. A floor that needs half the tools held back is not a floor worth claiming.

The floor is said, not found: before any test file runs, the PHP side asks the `php` it was given
for `PHP_VERSION_ID`, and a PHP older than 8.4 refuses the run with exit 2 and its version:
`the PHP side runs on PHP 8.4 or newer, and php8.3 is PHP 8.3.37`. A run with only Vitest tests
asks nothing of PHP. The floor is one constant, `crucible_php::PHP_FLOOR`.

Measured 2026-12-12, with the PHP side's `php` the version under test, the whole workspace's 415
tests and the 4 oracle tests:

| PHP | Coverage driver | Tests | Oracle |
|---|---|---|---|
| 8.4.28 | Xdebug 3.5.3, loaded in `develop` mode (D-076 switches it) | 415 pass | 4 pass |
| 8.4.28 | pcov 1.0.12 | 415 pass | |
| 8.5.13 | Xdebug 3.5.3 | 415 pass | 4 pass |
| 8.6.0 | Xdebug 3.6.0alpha1 | 415 pass | 4 pass |
| 8.6.0 | pcov 1.0.12 | 415 pass | |

CI runs the tests on 8.4, 8.5 and 8.6 with Xdebug, on 8.4 and 8.6 with pcov, and the oracle tests
on all three.

Rust 1.99.1, the declared `rust-version`, builds the workspace and passes its tests.

### D-078: 1.0.0 on every crate

Every crate carries the workspace's version, 1.0.0, and the Rust side's reports and events carry
it as they carried 0.1.8 (D-062). A lib crate depends on another by path and version, so each one
publishes. `cargo publish --workspace --dry-run` packages and verifies all six, each against the
others as packaged. On crates.io, checked 2026-12-12, `crucible-core` belongs to another project,
so the rules crate is `crucible-rules`; `crucible-events`, `crucible-report`, `crucible-php` and
`crucible-rust` were free, and `cargo-crucible` is this repository's.

### D-079: the documents are held to the code

D-058 holds HELP.md's `## Options` table, the Rust side's, to its parser both ways. The PHP side's
options are a table of their own, `## PHP options`, held the same way to the PHP side's parser and
its usage line. `crucible-rust` keeps its own copy of MANUAL.md, since `manual` prints it and a
published crate can include only its own files; a test holds that copy equal to the root's.

### D-080: project configuration in `crucible.toml` and configurable cache paths

The Rust side reads an optional `<root>/crucible.toml`, falling back to
`<root>/tests/crucible.toml`, then Cargo metadata (`[workspace.metadata.crucible]` and the root
package's table). The file uses the same tables already carried in metadata (`checks`, `plugins`,
`runners`, `laravel`) plus `cacheDirectory`; a file replaces Cargo metadata configuration, and
`--config FILE` names another file while `--no-config` ignores files and metadata to use defaults.
The TOML parser is `toml` 0.8; invalid TOML or a bad `cacheDirectory` refuses the run before tests.

`cacheDirectory` is relative to the root unless absolute and defaults to `target/crucible`. It
holds `history.json`, `last-failed.json`, `mutants-fingerprint`, `mutants-previous.json` and
`changed.diff`. Cargo metadata's `cacheDirectory` remains the fallback when no file exists.

The PHP side's `crucible.md` declarations gain `cacheDirectory` (default `.crucible.cache`) and
`tests` (default test paths when no paths are given), and the PHP CLI gains `--config FILE` and
`--no-config` with the same precedence. `--init` now writes a starter `crucible.toml` into the
root instead of appending a metadata table to `Cargo.toml`; an existing file exits 1. This
supersedes D-018's "no separate config file" and D-053's append behavior.

### D-081: the JavaScript side is Crucible's runner, or one that speaks its protocol (amended by D-095, D-096 and D-097)

The workspace gains an eighth crate, `crucible-js`, and the PHP side's root `crucible.md` gains a
`js` declaration: `{}` runs Crucible's own runner, `{"runner": "script", "node": "node"}` starts a
project script that speaks `crates/js/PROTOCOL.md`. `js` and `vitest` are mutually exclusive (D-070
stays for projects on Vitest): a project's JavaScript tests run on one of them. Node 22.15 or newer
is the floor and an older `node` refuses the run by name.

Crucible's runner is JavaScript because it must run inside the project's own `node` (Node's type
stripping for TypeScript, and the project's Vite when present for Vue SFCs, aliases and plugins).
It is embedded in the binary as files written once per build to a fingerprinted temp directory, and
answers `import ... from 'vitest'` with its own API: `describe`, `it`/`test`, hooks, `it.each`,
`expect` and its matchers, `only`/`skip`/`todo`, assertions counted so a passing test with none is
`risky`, `AssertionError` as `fail` and anything else as `error`, and the same outcomes, ids and
event stream as the PHP runner. Test files are `*.test.*` or `*.spec.*` scripts under the run's
paths, excluding hidden folders, `node_modules` and `vendor`.

The built-in API covers `describe`, `test`/`it`, hooks, `only`/`skip`/`todo`, `it.each`,
`expect`'s matchers, `vi.fn`/`vi.spyOn` with `toHaveBeenCalled*`/`toHaveReturned*`, fake timers
(`vi.useFakeTimers`, advance/run, `setSystemTime`), `expect.extend`, `expect.poll`, and file or
inline snapshots. Module mocking (`vi.mock`/`vi.hoisted`) and Vitest's snapshot update mode are
not claimed; a project that needs them keeps D-070's `vitest` tier or names a worker such as
vc-test. Snapshots live at `__snapshots__/<file>.snap` in a small `exports` format and are written
when absent, matched when present; mocks and fake timers reset at each file.

Workers are warm: `src/pool.rs` starts one immediately and another only while the work left,
spread over the workers running, would outlast a worker's start plus its first file, up to
`--jobs`. Measured 2026-12-19 on Node 24.24.0 over a generated Vue SFC suite (120 files, 240
tests, SSR render through the project's Vite): built-in runner `--jobs 1` 1.24 s, `--jobs 2`
0.99 s, `--jobs 4` 1.02 s, `--jobs 8` 1.22 s; the same files through vapor-chamber's vc-test
worker 1.96 s / 1.64 s / 1.58 s / 1.74 s. The adaptive pool's restraint (two or four workers pay;
eight overshoot) is the reason it does not start all `--jobs` at once. PHP and JavaScript files
run together: `split_jobs` splits `--jobs` in proportion to each side's file count, at least one
worker per non-empty side, and their worker messages share one channel/consumer for one stream,
tally, history and map. Every file runs in a fresh module graph in the same process (packages and globals shared,
as a Vitest worker with isolation off); a worker that dies while running a file reports that file
broken and a fresh worker takes the rest. The protocol is stdin: one file a line; stdout: the
rules' event frames plus `worker` lines (`ready`, `done`); anything else is a stray line. A file is
done when its `done` line arrives, so tests driving `process.stdin` get a stand-in. A named runner
takes the same flags (`--crucible-worker <rules.json> <root> <filter>`): vapor-chamber's vc-test is
the first, so its suite runs in a Crucible run, live map and coverage included.

`--changed` and `--related` reuse the Vitest tier's impact decision (`vitest::impact`), and for a
related set Crucible reads the test files' imports in Rust with Oxc (`crucible-js::graph`, `.vue`
script blocks included) without starting `node`. Under `--coverage` the worker takes V8's precise
coverage through its inspector at each test's start and end; `crucible-js::coverage` turns the
ranges into the same per-test lines, executable lines, loaded files and hashes as the PHP side,
using Oxc for statement starts and inline source maps for Vite-transformed modules. Both run in the
same stream, tally, report and exit code as PHP. `NODE_COMPILE_CACHE` under the run's cache folder
keeps V8's compile cache between runs. The shared `crucible-rules::embed` installer writes both
runners' embedded files to fingerprinted temp folders, and `runner_files!`/`runner_handle!` keep
the two crates' install and fingerprint code in one home (zero `cargo cpd` clones).

Protocol conformance is checked on both sides and together: Crucible's `crates/cli/tests/js.rs`
and `crates/js/tests/runner.rs` cover the built-in runner, an external worker, concurrent PHP/JS,
related selection with both runner choices and snapshots; vapor-chamber's
`tests/vc-test-crucible-worker.test.ts` covers vc-test's worker; its CI job `crucible-worker`
builds this `cargo-crucible` and runs `scripts/vc-test/crucible-conformance.mjs` with `--coverage`
and `--related`, asserting events, selection, exit code and coverage artifacts together.

### D-083: PHP parity, the PHPStan bridge and a mild Kaly harvest

The PHP side catches up to features PHP Crucible proved in Laravel and Pest suites, without
copying its package structure:

- **Doubles**: `Double\Factory` generates a mock class from reflection (methods typed as the
  target declares), `DoubleState` records calls and expectations, and `TestCase` verifies unmet
  expectations after `tearDown()`. PHPUnit's `createMock`/`createStub`/partial/configured/builders
  and `any`/`never`/`once`/`exactly`/`atLeast`/`atMost` are the spellings.
- **Assertions**: `MoreAssertions` and `MoreMatchers` add the common PHPUnit/Pest surface;
  `check()` (boolean and callback forms, with `CheckFailure`) and `notTo*`/`value()` are a
  mild harvest from lekoala/kaly-tests; its control-signal rule that `toThrow()` never swallows
  an `AssertionFailed`/`Skipped`, and its refusal of unsupported `toContain()` subjects even
  under `not`, were fixed here too. Its resource planner/proof engine was not adopted.
- **Snapshots**: `Snapshot` uses the same `__snapshots__/<file>.snap` `exports[...] = ...;` shape
  as the JavaScript runner, written when absent and matched when present; `--update-snapshots`
  replaces them. This is the shared cross-side snapshot design.
- **Property tests and arch rules**: `Gen` draws simple PHPStan types and `property()`/`table()`
  register generated and row tests; `Arch::detail` reads extends/implements/traits/backing
  types/methods/properties per class and `ArchCall` judges the Pest architecture vocabulary,
  with `ignoring()`.
- **PHPStan**: the embedded extension adapts PHP Crucible's `AssertConditions`,
  `ExpectationNarrowing` and chain/subject extensions to `Crucible2\Runner`; `checks.rs` wraps
  the project phpstan.neon with the extension and passes `--autoload-file` for the runner's
  autoload. `--phpstan-init` materialises `phpstan-crucible.neon` and the runner under the cache.
  The type-test suite and dataset closure typing remain future work.
- **Developer loop**: `--parallel`, `--shard M/N`, `--dirty`, `--exclude-filter`,
  `--run-test-id`, `--test-id-filter-file`, `--test-files-file`, `--watch`,
  `--update-snapshots`, `--phpstan-init`; helper subcommands `extensions`, `migrate-config`
  (phpunit.xml to a starter crucible.md, detecting Vite/Vue tests and vc-test workers too),
  `mutation-index` (covered lines to tests) and `mutate` (comparison-operator mutation proof
  with `file:line` targeting, `--require-detected`, `--json=proof.json`, restoration
  verification and per-mutant verdicts). A full Kaly-style resource planner/proof engine is not
  ported.
- **Cross-side fixture**: `crates/js/tests/fixture-vue` pairs a PHP test with Vue SFC tests; the
  CLI test `php_and_vue_sfc_tests_run_together_with_coverage` runs both concurrently through the
  built-in JS runner and project Vite, asserting one report and coverage-lines containing both
  PHP and Vue source entries.

### D-082: one terminal UI for every side

The terminal pieces the Rust side kept in `crates/rust/src/tui` (capabilities, presenter, screen,
terminal) move to a new crate, `crucible-ui`, together with the run map and what it leaves on
screen (live, map, report). The Rust side draws its map through it, and the PHP/JavaScript CLI
opens the shared map when stdout is not a report, TeamCity, testdox or a plugin view, on a
terminal that redraws; `auto` and `map` are inline, `map-fullscreen` uses the alternate screen, and
`plain`, `console` and `console-fullscreen` keep the report alone. Those six are built-in view
names (D-050's plugin lookup ignores them); any other `--view` still resolves a declared
progress-view plugin. The map keeps a fixed height, one cell per test, history's test counts as
the expected total, paging on large runs, current test, elapsed/remaining time, wall clock and a
progress bar; redraws are throttled to 80 ms and tick each second while nothing arrives. Closing
it prints the passed tree, then the problems and counts, then the verdict last for an inline run;
a pipe, CI, `TERM=dumb` or a narrow terminal keeps the plain report. This supersedes D-028's
Rust-only placement while keeping its POSIX-first, dependency-free terminal and D-029's stream-fed
map; the map now also covers the PHP, JavaScript and Vitest tiers of a run.

### D-084: Markdown documents, matcher v2 and the double harvest

- **Markdown documents (D-208, D-211, D-213).** `Markdown::toPhp()` compiles CommonMark `php`
  fences (backticks or tildes, up to three spaces of indent, info word `php`) into line-preserving
  PHP, blanking a block's own leading `<?php`. `Markdown::cells()` finds the test files a document
  holds: a heading with its own code is one, a fence led by `@file Name` opens another under the
  same heading, anchors are id-safe slugs (`top` for the root, `-2`/`-3` on repeats). A document
  with one cell keeps its old ids; several carry `#<anchor>` in ids and snapshot names. Each cell
  compiles and loads with its own `uses()` and prologue while definitions are shared in document
  order; a cell that cannot compile becomes one errored `compile error` test while the others
  still run. `depends()` is refused by name across test files or against a duplicate declaration.
  A document with a `Step` heading stays one cell because its headings are Crucible steps.
- **Matchers (D-220, D-221).** A negated matcher added with `expect()->extend()` runs its positive
  form and passes only when that fails; `toThrow()` takes Pest's `$exceptionMessage` then
  `$message`, shown above the failure.
- **Double engine harvest.** From jasonmccreary/double, into our own embedded PHP double runtime
  (no dependency, no Mockery clone): `Argument` matchers (`any`, `type`, `same`, `pattern`,
  `contains`, `capture`, `satisfies`, `all`, `remaining`, `none`, `not`); specificity ordering
  (most specific expectation wins, then most recent); sequential returns holding the last value;
  capture after the match is chosen; did-you-mean method-name checking and received-call details
  on unmet expectations; safe defaults for self/static/enum/union returns; and verified
  expectations counting as assertions so expectation-only tests are not risky. The declared
  `mockery` alias remains a small compatibility facade over the same runtime.

### D-085: frontmatter, side selection and gating checks

- **Frontmatter (D-210, D-211 extended).** A Markdown document may open with a YAML frontmatter
  block, parsed by a small built-in subset (maps, lists, flow `[]`/`{}`, scalars; no dependency).
  Compilation blanks the block so line numbers stay the Markdown's. Root `crucible.md` accepts
  the same declarations as its json fence. Test documents read `uses`, `datasets`, `group`,
  `skip`, `alone`, `vars`, `tags`, `refs` and per-anchor `cells`; unknown keys stay context.
  Context merges root → ancestor scopes → document → cell (maps merge, lists/scalars replace),
  and `meta()`/`$this->meta()` plus closure-parameter injection expose it. JS/Rust exposure is
  future work.
- **Side selection.** `--only php,js,vitest` filters sides before discovery so skipped sides start
  no workers; `--only php` and `--only js` select one side without legacy test shapes.
- **Gating checks (D-204 extended).** A check may declare `gate: true` (PHPStan defaults to gate)
  so a failure stops the run before any test worker starts, emits check events and `run:finish`,
  skips the test step, exits 1 and leaves the test cache untouched. `--no-gate` runs the tests
  anyway for diagnostics.

### D-086: run-scoped memo and frontmatter fixtures

`CRUCIBLE_MEMO_DIR` is a per-run folder under `.crucible.cache/memo/<pid>-<nanos>` created by the
CLI and passed to each PHP runner. `Memo::remember()` uses a hash-named value file plus an
advisory lock file: the first worker computes and atomically renames the serialized value; other
workers wait, re-check, and read it. `memo($key, $closure)` exposes it directly, and frontmatter
`fixtures:` (callable `call`, `command` with optional `json`, or static `value`) exposes
`fixture($name)` through the same single-flight path. The folder is removed after the run.

### D-087: selection criteria and the phpstan-crucible harvest

- **Selection criteria.** `--tag`/`--exclude-tag`, `--ref KEY=VALUE`/`--exclude-ref`,
  `--group`/`--exclude-group` pass a JSON criteria document through `CRUCIBLE_SELECTION` to the PHP
  runner, which matches each test against its cell's merged frontmatter context and its
  `->group()` list before rows run; repeats are OR, kinds AND, exclusions win. `--capabilities`
  prints a machine-readable JSON document for agents and editors.
- **PHPStan extension harvest.** From `cruciblephp/phpstan-crucible`, adapted into
  `Crucible2\Runner\PHPStan`: `SensitiveParameterLoggedRule` (with `SensitiveParameterVisitor` and
  `SensitiveValue`) reports `#[\SensitiveParameter]` values reaching PSR-3 message/context;
  `MethodNotCoveredCollector`/`MethodNotCoveredRule` report methods with executable lines no test
  ran from `coverage-lines.json` v2 (hash-checked) or Clover; `ObservedIterableTypeRule` reports
  untyped array/iterable slots with observed types from `observed-types.json`;
  `CrucibleDataCollector`/`CrucibleDataRule` report missing, unreadable or stale data once per
  analysis. The extension parameters `crucibleCoverage.path` and `crucibleObservedTypes.path`
  default to `auto` (`.crucible.cache` when the project has Crucible files). No package dependency
  is added: the classes ship in the embedded runner and load through the extension's services.

### D-088: test listing and `path:line` selection

The PHP runner takes `CRUCIBLE_LIST_ONLY=1` and, after loading scopes, cells, frontmatter and
selection criteria (but before hooks or bodies), prints one JSON line per selected test row with
id, file, name, anchor, dataset, declaration line, groups, tags, refs and skip reason. The CLI's
`--list-tests`, `--list-test-ids`, `--list-test-files` and `--list-tests-json` run after selection
and sides, skip checks and workers, and exit 0. `CRUCIBLE_LINE` (from `path:line`) runs only the
test declared on the last test line at or above that Markdown line; a line above the first test is
refused and the file does not run.

### D-089: per-file result cache and workspace locks

`result_cache::ResultCache` fingerprints each PHP test file by its dependency closure from
`runner/graph.php` plus `coverage-map.json` edges, scopes, config/bootstrap/environment files,
runner/PHP version, `declared.ini` and a hash of the project's PHP tree (all PHP-family files,
declared source files and test/config data files), since the class graph cannot see functions,
`require`d files or framework helpers; a source change therefore invalidates cached files rather
than risking a false green. Only all-pass/all-skip entries are stored per file under
`.crucible.cache/file-results/`, never when a selection/filter/line/coverage/observe/snapshot-update/
order/browser option could change what runs, and never for frontmatter `cache: false`. Reused tests
emit `cached` (a rules outcome with severity 0, distinct from `pass`). Workers take an atomic file
lock under `.crucible.cache/locks/` (pid metadata, 10-minute stale reclaim) with `--lock-timeout`
(default 300 s); after waiting, a worker reloads the cache and reuses a fresh matching entry or runs
the file holding the lock, saving the cache before release. `--no-cache` disables reuse and writes
while keeping locks.

### D-090: MCP server for agents

`cargo-crucible mcp` (PHP side) serves newline-delimited JSON-RPC 2.0 on stdio: initialize, ping,
tools/list and tools/call for `crucible_capabilities`, `crucible_list_tests`,
`crucible_run_tests` and `crucible_last_failed`. Tools spawn the same binary with `--root` and the
existing selection flags, so MCP stays a thin adapter over the CLI contract: listing is
`--list-tests-json`, running is `--format json`, and last-failed reads
`.crucible.cache/results.json`. Successful runs return pure JSON stdout as the tool text; exit
codes >= 2 are marked `isError` and include stderr.

### D-091: frontmatter context on the JavaScript side

`declared::context_for` merges root and ancestor `crucible.md` frontmatter in Rust (reusing the
same YAML subset parser as run declarations) and promotes `vars` to top-level values, writing the
per-file map to `.crucible.cache/js-meta.json` (`CRUCIBLE_JS_META_FILE`). The built-in JavaScript
runner sets the context before loading each file; `api.mjs` exports `meta(key, fallback)` (also on
`globalThis.crucibleMeta`) and aliases `crucible` beside `vitest` in both Node and Vite loaders, and
test/hook bodies receive the context object as their first argument. Root declaration frontmatter
accepts `vars`, `tags`, `refs` and `fixtures` as context keys without changing run configuration.

### D-092: frontmatter context on the Rust side

The shared frontmatter parser moved to `crucible-rules::frontmatter` so the CLI and Rust side read
one implementation. At startup the Rust side merges root `crucible.md` frontmatter, promotes
`vars`, writes `meta.json` under the configured cache directory, and exports each top-level value
as `CRUCIBLE_META_<UPPER_SNAKE>` (lists/maps as JSON) plus `CRUCIBLE_META_FILE`. Every cargo,
nextest and rustdoc child inherits them. Per-Markdown-file merge remains future work.

### D-093: JavaScript cells in Markdown documents

`crates/js/runner/markdown.mjs` compiles a `.crucible.md` document's `js`/`ts` fences into one
line-preserving module (non-code lines blank; `ts` types stripped with positions kept), and both
loaders compile it on import: a `load` hook in the Node loader and a Vite plugin for the Vite
loader; `crucible` and `vitest` both resolve to the runner API. Discovery adds `.crucible.md`
files holding a `js`/`ts` fence (`crucible_js::markdown_has_script`), leaving PHP-only documents
out; PHP and JS workers run the same document's respective fences, snapshots share the
`__snapshots__/<doc>.snap` store, and the file's own frontmatter joins the JS context merge.

### D-094: PHPStan type tests in Markdown documents (config key superseded by D-099)

Root `crucible.md` declares `typeTests` (a path, list, or object with `path`/`paths` and optional
`phpstan` configuration) pointing at `.crucible.md` documents. A document participates when it
holds a CommonMark `types` fence; its `types` fences compile to line-preserving PHP under
`.crucible.cache/type-tests/`, and the PHP runner (which reads only `php` fences) ignores them.
Inside a `types` fence, each `assertType()`-family call and each `// crucible-type-error <id>`
line is a test; one PHPStan analysis over the compiled files decides them and maps report lines
back to the Markdown document. Assertions pass with no message on their line; expected type errors
pass only when that identifier is reported there; unexpected errors and a document with no
assertions are errored; missing PHPStan is an error result. Results fold into the shared `types`
suite after the PHP/JS workers.

### D-095: one project configuration, `crucible.toml`, for every side (shape superseded by D-101)

The project configuration introduced in D-080 is the only run configuration for PHP,
JavaScript and Rust: `<root>/crucible.toml`, else `<root>/tests/crucible.toml`, with
`--config FILE` naming another TOML file and `--no-config` ignoring it. Cargo metadata remains
only the Rust fallback when no file exists. D-066's root `crucible.md` JSON fence and frontmatter
declarations are removed; a `crucible.md` (root included) is a directory scope and frontmatter
context, never the run's declarations.

The general TOML table is read by every side. PHP and JavaScript read `bootstrap`, `declare`,
`source`, `ini`, `environment`, `coverage`, `checks` (`command`, `phpstan`, `phpcpd`), `impact`,
`vitest`, `js`, `browser`, `plugins`, `cacheDirectory`, `tests` and `typeTests`; the PHP loader
ignores Rust-shaped `checks` entries (`argv`) and the `laravel`/`runners` tables, while the Rust
loader ignores PHP-shaped `checks` entries. The PHP result-cache fingerprint and change selection
include `crucible.toml`, and `migrate-config` writes `crucible.toml` rather than root
`crucible.md` (adding `[compat] jsFiles = true` when standalone `*.test.*`/`*.spec.*` files are
present). This fixes the porting oversight where D-080 added the general TOML file but left the
PHP/JS side reading root `crucible.md`, and supersedes D-066.

### D-096: legacy inline PHP and standalone JavaScript discovery are opt-in (renamed `[scan]` by D-101)

The legacy shapes stay available for porting, but neither is discovered by default. `crucible.toml`
takes one `[compat]` table of booleans, both false when absent: `inline = true` lets the PHP
discovery scan declared `source` folders for `.php` files carrying `#[Check]`/`@crucible`; `jsFiles
= true` lets the JavaScript discovery include standalone `*.test.*`/`*.spec.*` files beside
`*.crucible.md` documents. The default `js = {}` runs Markdown `js`/`ts` cells only, and default PHP
discovery runs `*.crucible.md` only, so the encouraged shape is also the path an agent takes.
`vitest` remains the explicit legacy runner declaration, and the runner's inline support stays
behind the PHP opt-in. Unknown `[compat]` keys and non-boolean values refuse the run. The declared
opt-ins are named in the run header (`compat inline`, `compat jsFiles`).

### D-097: the built-in JavaScript runner replaces the Vitest tier

The new JavaScript runner now covers the gaps that kept D-070's external Vitest tier: module
mocking (`vi.mock`, `vi.hoisted`, `vi.doMock`, `vi.unmock`, `vi.importActual`, `vi.importMock`)
through a source transform that hoists top-level calls into a per-file setup module and routes
static and dynamic imports through a per-file mock registry; and the project's test
configuration served from `crucible.toml`'s `[js]` table: `setupFiles`, `globals`, `testTimeout`,
`hookTimeout`, `environment: 'jsdom'` using the project's `jsdom`, `alias`, `define`,
`include`/`exclude` (filtering standalone files; Crucible Markdown documents are always held to
their own shape), and the mock reset flags. (D-098 later moves the parse/serve mechanism to one
shared parser.) The transform works in both the Node
loader and the Vite loader, preserving module isolation per file and in workers.

D-070's `vitest` declaration, `crates/cli/src/vitest.rs`, `--only vitest` and its tests are
removed; the JavaScript side is only `js`, built in or a named worker (`js.runner`, e.g.
vc-test). `migrate-config` points projects at `js` (and `[compat] jsFiles = true` when standalone
files are present). This supersedes D-070 and amends D-081's mutual-exclusion note.

### D-098: one TOML parser and a served run-configuration snapshot (worker transport superseded by D-100)

`crucible.toml` is parsed by one shared module, `crucible_rules::config`, with one search order
(`--config FILE`, then `<root>/crucible.toml`, then `<root>/tests/crucible.toml`) used by both
`crates/cli` and `crates/rust`. The CLI validates the PHP/JS keys once, applies their defaults
once (JS `testTimeout`/`hookTimeout` 5000, `environment = "node"`, `globals = false`, empty lists,
false mock-reset flags), and writes a run-scoped, fingerprinted JSON snapshot under
`<cache>/run-config/<pid>-<nonce>/config.json` (private permissions, removed when the run ends).
JavaScript workers receive its path as `CRUCIBLE_RUN_CONFIG` and its fingerprint as
`CRUCIBLE_RUN_CONFIG_FINGERPRINT`; they validate schema 1 and never parse TOML or project test
config files themselves. `vitest.config.*`/`vite.config.*` test options are no longer read at
runtime; Vite config remains Vite's for plugins and transforms. `include`/`exclude` glob matching
for standalone files lives in Rust beside the parser, so discovery needs no extra Node process.
The JSON is derived runtime state, not a second user-edited configuration.

### D-099: self-selected type tests, legacy root warnings and remaining JS edges (amended by D-101)

The `typeTests` config key is removed. Any `*.crucible.md` under the run's PHP test paths holding a
`types` fence is a type-test document, selected by the fence itself (the same self-describing
shape as JS/TS cells); PHPStan uses the configuration of a declared PHPStan check when present,
else `phpstan.neon`. With no types fences the types suite does not run at all.

Root `crucible.md` remains scope/context, but `crucible_rules::frontmatter::legacy_declaration_keys`
finds old declaration keys in its frontmatter or JSON fences and both the PHP/JS CLI and the Rust
side print a stderr warning pointing to `crucible.toml`; they are never read as configuration.

On the JavaScript side, when `[compat] jsFiles = true`, TOML `include` patterns may name custom
script filenames (any script under the run's paths is collected as a candidate and then filtered);
`--update-snapshots` rewrites existing JavaScript file snapshots through
`CRUCIBLE_JS_UPDATE_SNAPSHOTS`. The same normalized configuration is served read-only by
`cargo-crucible config` and the MCP `crucible_config` tool. Inline snapshot update and exact Vitest
`.snap` formatting remain explicit non-goals for now.

### D-100: JavaScript reads `[js]` directly from `crucible.toml` (amended by D-101)

The JavaScript worker no longer receives a JSON snapshot. `crates/js/runner/config.mjs` reads the
project's `crucible.toml` (or the path in `CRUCIBLE_CONFIG_FILE`, empty for `--no-config`) and
extracts `[js]` with a small dependency-free TOML reader in `toml.mjs`; the Rust CLI still parses
and validates the whole file before starting any worker, so PHP/Rust keep one parser while JS reads
the same TOML data directly. The run-scoped snapshot folder and `CRUCIBLE_RUN_CONFIG*` variables are
removed; `cargo-crucible config` and MCP `crucible_config` still print the normalized JSON document.

`[js] include`/`exclude` now apply uniformly to every JavaScript test file, including
`*.crucible.md` (no Markdown exemption; unset include keeps built-in discovery, exclude wins; custom
standalone names still need `[compat] jsFiles = true`). JavaScript snapshots use Vitest's `.snap`
format; old Crucible and Vitest files are readable, unknown formats are refused until
`--update-snapshots`, and `--update-snapshots` rewrites both file and inline snapshot values.

### D-101: namespaced configuration and frontmatter, bound by JSON Schema

The shape is made explicit and breaking, with `BREAKING-CHANGES.md` carrying the mechanical
replacements for agents:

- **TOML.** Shared keys stay at the top level (`cacheDirectory`, `tests`, `[checks.*]`,
  `[plugins.*]`, `[scan]`). Each side owns its table: `[php]` holds `bootstrap`, `declare`,
  `source`, `ini`, `environment`, `coverage`, `impact`, `browser`; `[js]` holds `runner`, `runners`,
  `node` and the test options; `[rust]` holds `laravel` and `runners`. `[compat]`'s two booleans
  are replaced by explicit `[scan] php` and `[scan] js` glob patterns, so discovery is still
  opt-in but expresses which files. `js.runner` is `"built-in"` or a name declared under
  `[js.runners.<name>]` (`script`, optional `node`); a raw script path is refused. The Rust
  loader flattens `[rust]` into the `crucible` metadata table it already reads, while the Cargo
  metadata fallback keeps its old shape.
- **Frontmatter.** Only `crucible:` (recognized controls: `uses`, `datasets`, `group`, `skip`,
  `alone`, `tags`, `refs`, `vars`, `fixtures`, `cells`, `cache`, `js_runner`) and `meta:`
  (arbitrary custom context, reserved names refused) are allowed at the top level. The runners
  still fold the normalized map into the same flat context (`vars` promotion and `meta()` keys
  keep working), and old flat frontmatter is refused with a pointer to the migration document.
  Legacy run-declaration keys in root scope frontmatter are still warned about and ignored.
- **Per-document runner.** `crucible.js_runner` in a document or ancestor scope selects
  `"built-in"` or a `[js.runners.<name>]` worker for that document; `[js] runner` is the project
  default. Files are grouped by effective runner, one worker pool per runner, with the `--jobs`
  budget split across groups; one document stays one module/worker, and standalone files use the
  default. An unknown name refuses the run naming the file.
- **Schema as a gate.** `crates/rules/schema/config.schema.json` and
  `frontmatter.schema.json` are shipped with `crucible-rules` and published under `site/schema/`.
  A dependency-free validator in `crucible_rules::schema` checks every parsed `crucible.toml`
  (the PHP/JS loader parses its shape first for specific errors, then validates the whole
  document so `[rust]` and unknown keys cannot slip through; the Rust loader validates before
  reading) and every frontmatter block (with the PHP runner mirroring the same checks). The CLI
  serves them with `cargo-crucible schema [config|frontmatter]`, MCP exposes `crucible_schema`,
  and `cargo-crucible config`/MCP `crucible_config` print normalized schema 2 including `scan`,
  `js.runner` and `js.runners`. `migrate-config` writes the new shape (`[php]`, a named `vc-test`
  runner, `[scan] js`). Old keys fail with errors pointing at `BREAKING-CHANGES.md`.

### D-102: native CDP accessibility reads Chrome's own tree

The native CDP browser backend resolves `role=` selectors, accessible names, snapshots, and audits
against Chromium's `Accessibility.getFullAXTree`. Each DOM node's AX role, name, description,
state, and ignored flag are painted into a `WeakMap` keyed by the node, so role, name, and state
matching agree with assistive technology instead of a DOM approximation. `Page` exposes the tree
(`accessibilityTree()`), a role/name snapshot (`ariaSnapshot()`), accessible names, reflow and
horizontal-overflow checks, media emulation (`emulateMedia()`), and a static
`auditAccessibility()`/`assertAccessible()` suite whose 20 rules report WCAG criteria, selectors,
and `incomplete` findings for contrast that needs manual review, such as backgrounds with images
or gradients. `focusTrail()`/`assertFocusVisible()` press real Tab keys and compare computed
focus styles. The audit, fallback snapshot, and accessible-name scripts also run through the
Playwright backend's page evaluation; media emulation and real Tab focus traversal require
`backend = "cdp"`.

### D-103: native CDP keyboard, waits and performance

The native CDP backend parses a full key grammar into CDP key events: letters, digits,
punctuation (with the Shift it implies), named keys from `Enter` and arrows through `F1`–`F24`
and the numpad, and `Alt`/`Control`/`Meta`/`Shift` modifiers, dispatched as real modifier and
key down/up events. `Page::press()` sends a chord to the focused element (native CDP only), and
`fill()` also handles contenteditable elements. `navigate()` honors `commit`,
`domcontentloaded`, `load` and `networkidle` with a timeout; `waitFor()` accepts selector states
`attached`, `detached`, `visible` and `hidden`; `waitForScript()`, `waitForLoadState()`,
`waitForReady()` and `pause()`/`waitForTimeout()` round out condition-based waits. Native
selector and position waits run as one in-page promise rather than repeated CDP polling.

The driver keeps one isolated execution world per document until navigation, waits on a
condition variable for event barriers and network idle instead of polling, caches accessibility
metadata by a DOM mutation version, skips non-element AX roles, and resolves and paints AX
metadata with batched CDP calls. `[php.browser] executable` selects a specific Chromium-based
browser (with `CRUCIBLE_CHROME` overriding it); `headed`/`devtools` show the browser window and
developer tools for preview, and `endpoint` drives a remote CDP websocket instead of launching a
local browser. The native selector engine adds `label=`, `placeholder=`, `alt=`, `title=`,
`testid=`/`test-id=`, `xpath=`, `text-is=`, `text-matches=` and `has-text=`, and traverses open
shadow roots for CSS, text, role and label matching. The CDP transport remains Chromium-only
because modern Firefox no longer speaks CDP.

