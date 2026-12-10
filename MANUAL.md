# Crucible for Rust — Manual

**Status:** `0.1.6`, published on crates.io. This manual describes what the binary does today,
and marks the next decisions separately. It is the document the website renders.

## 1. What Crucible is

Rust already has a test harness: `#[test]` and Cargo/libtest, plus `cargo nextest`, doctests,
`rstest`, `proptest`, `insta` and Laravel for Rust's `#[laravel::test]`. Crucible does not
replace that harness.

Crucible is the loop around it:

- run the tests the change affects, not the whole workspace;
- run the checks that belong to the change;
- fold every outcome into one report and one exit code, and with `--reproducible` write the
  same bytes for the same code (D-041);
- speak a format an agent can read without spending its context.

The same method as Crucible PHP: orchestrate the real thing, declare a foreign harness, and
when uncertain, run more rather than silently select less.

## 2. Requirements and install

- Rust 1.99 or newer, with `cargo` on `PATH`.
- Git, for `--changed`. Without it, the run selects the whole workspace.
- `cargo-cpd` (optional), for `--check cpd`.

From crates.io:

```bash
cargo install cargo-crucible
```

From a checkout:

```bash
cargo install --path crates/cargo-crucible
```

From the Git repository:

```bash
cargo install --git https://github.com/cruciblerust/crucible cargo-crucible
```

Both install the `cargo-crucible` binary, so Cargo exposes it as `cargo crucible`.

## 3. The loop

```bash
cargo crucible
cargo crucible --changed
cargo crucible --dirty
cargo crucible --changed=main
cargo crucible --related src/lib.rs,crates/cart/src/lib.rs
cargo crucible --last-failed
cargo crucible --changed --format agent
cargo crucible --changed --executor nextest --retries 2 --check cpd,fmt,clippy
cargo crucible --changed --executor nextest --shard 1/4
cargo crucible --check laravel
cargo crucible --no-tests --check laravel
cargo crucible --format agent --report junit=target/crucible-junit.xml
cargo crucible --doctor
cargo crucible --watch --changed --format agent
cargo crucible --list
```

The first command runs the whole workspace. `--changed` narrows to the packages touched by
files changed since `HEAD` (staged, unstaged and untracked, with `target/` left out).
`--dirty` is the same working-tree spelling; `--changed=<ref>` compares with a branch or commit
instead. `--related` maps named files to packages; `--last-failed` reuses the packages of the
last non-zero run. The report names the selection source, files, packages and executor before the
steps. When the project depends on `laravel-rust` and has `src/app.rs`, the default also runs
the `laravel` check; it needs no external tool.

### Execution

`--executor auto` is the default: it runs `cargo nextest run` when `cargo nextest` is installed
and falls back to `cargo test` otherwise. `--executor cargo` and `--executor nextest` choose one
explicitly; an explicit nextest that is not installed is an error, not a silent fallback.

Both executors run every selected test after a failure (each gets `--no-fail-fast`), and a
selected package without tests does not fail on either (nextest gets `--no-tests pass`); a run
that ran no test at all fails in Crucible's own `empty-test-suite` step (D-057). `--stop-on-failure` stops at each
runner's own granularity: nextest runs each test as its own process and cancels the tests not yet
started, and the `tests` step carries its `N/M tests were not run` warning; cargo finishes the
failing test binary, because libtest runs every test in a binary, and skips the binaries after it,
doctests included. Under nextest the doctest step is then skipped too.

`--retries N` and `--shard M/N` are nextest options and require the nextest executor. `--shard`
uses nextest's `hash:M/N` partition, so adding tests does not move the existing ones between
shards. `--list` always uses `cargo test -- --list`; a listing is not a run.

`--test-threads N` runs the test harness with N threads: cargo gets `-- --test-threads=N`,
nextest gets `--test-threads N`. `--jobs N` bounds the build: cargo gets `--jobs N`, nextest gets
`--build-jobs N`. The doctest step follows both. They conflict with `--list`, `--doctor` and
`--no-tests`.

`--exclude-filter NAME` leaves out the tests whose name contains `NAME`; repeat it for more. Every
runner gets it as libtest's `-- --skip NAME`: cargo (doctests included), nextest and the doctest
step, so an excluded test runs on neither executor. It combines with `FILTER`, which selects
first. It conflicts with `--list`, `--doctor` and `--no-tests`. `FILTER` selects doctests too,
by name, on both executors.

nextest does not run doctests. With the nextest executor, Crucible adds a `doctests` step through
`cargo test --doc`; a binary-only package gets a `SKIP` because Rustdoc has no library target to
test.

### Live view

`--view auto` (the default) draws an inline live view on an interactive terminal: the phase, a
spinner, the selection and executor, and the steps already completed. `--view map` shows the suite
as cells — pending, passed, failed, skipped — with counts, the current test and a progress bar.
The map describes a test run; a checks-only run (`--no-tests`) reads better in `--view console`.
`console-fullscreen` and `map-fullscreen` use the alternate screen and restore the scrollback on
exit. It is POSIX-first, written in Crucible itself, and adds no dependency. It never runs under CI,
in a pipe or with `TERM=dumb`; those keep the plain report. `--view plain` always uses the plain
report, and any explicit `--view` needs `--format human`.

With `--watch`, the live view stays open across runs. `q` quits and prints the last report, `r`
reruns now, `a` runs the whole workspace and `f` runs the last-failed selection. Fullscreen uses
the alternate screen on POSIX and the native Windows console; other platforms use the inline
view.

The inline frame redraws the same rows and leaves the final report below; the fullscreen variants
own the alternate screen and restore the scrollback on exit. The view is not used with `--doctor`
or `--list`. `--report` files are written after the view finishes (after `q` in watch mode).

`--no-tests` is the analysis-only mode: it runs the `--check` steps and the configured checks,
and skips the test suite and doctests. It is meant for an agent or a pre-commit hook that needs
the wiring pass in milliseconds. It needs at least one check, conflicts with `--list`,
`--retries`, `--shard`, `--filter`, `--executor` and `--doctor`, and does not overwrite the
last-failed test state.

### Diagnostics

`--doctor` checks the project instead of running it. `cargo`, `git` and `cargo metadata` are
required; `cargo nextest`, `cargo cpd`, `cargo fmt`, `cargo clippy`, `cargo llvm-cov` and
`cargo mutants` are optional and reported as `SKIP` when missing; a run that asks for one reports
it `missing` with its install command, never `failed` (D-037). A required failure is an
error, so the exit code is `2`. The report uses
the same `human`, `agent`, `json`, `markdown`, `junit`, `sarif`, `ndjson` and `pdf` writers.

### Watch

`--watch` runs once, then polls the tracked and untracked files for a size or modification-time
change and runs again. `target/` and `.git/` are ignored. It is a polling watch, not a platform
event watcher; Ctrl-C stops it. `--watch` refuses `--format pdf`, because the PDF is a file, not
a stream, and supports the other formats.

## 4. Selection

Selection is deliberately coarse today: a changed file maps to the Cargo package whose
directory contains it, using `cargo metadata`. The runner passes `-p <package>` to the executor.

- `--changed` and `--dirty` compare the working tree with `HEAD`, including untracked files.
- `--changed=<ref>` compares with a branch or commit as well, so a committed change since that
  ref is selected too.
- `--related` maps the named files to packages; a file outside every package runs the whole
  workspace.
- `--last-failed` reads `target/crucible/last-failed.json`. A passing run clears it; a failing
  run records the selected packages, and an empty list means the whole workspace.
- A change under `crates/foo` selects `foo` only.
- A changed workspace `Cargo.toml` or `Cargo.lock` at the root selects no package, so the whole
  workspace runs.
- A file outside every package also runs the whole workspace.
- `target/` is ignored even when a project's `.gitignore` does not cover it.
- Without git, or with a ref git cannot read, the whole workspace runs rather than nothing.

### Order, repeat and history

`--order-by` and `--repeat` run the tests through Crucible's own executor: it builds the test
binaries, then runs each test alone, `<binary> --exact <name>`, in the package's directory with
the variables Cargo gives a running test, as nextest does. Libtest's shuffle is nightly-only and
nextest has no order, so the order is Crucible's: `random` is a Fisher–Yates shuffle over
SplitMix64, so a seed replays its permutation; `defects` runs first the tests that failed
recently (failed 5, skipped 1, each run further back counting half, ties to the shorter);
`duration` the fastest first; `size` reads `crucible(size = "small"|"medium"|"large")`.
`--retries` works there too. Doctests and Markdown tests run after, in their own steps.

Runs through Crucible's executor, nextest and `--executor cargo` keep each test's last eight
outcomes and last duration in `target/crucible/history.json`. Libtest prints no test's time on
stable, so a Cargo run records the outcome and keeps the last duration known. A test that passed
only on a retry is listed in a `flaky` step with the runs it has been flaky in; `--fail-on-flaky`
makes that step fail.

`--profile` lists the ten slowest tests in a `profile` step, each with its time and its share of
all the tests' time; a retried test counts every attempt, an ignored one is left out, and a run
with no time prints none. Libtest gives no test's time on stable, so without nextest the run
goes through Crucible's executor, and the executor line says `profile`.

| Option | Meaning |
|---|---|
| `--profile` | List the ten slowest tests in a `profile` step, each with its time and its share of all the tests' time. Uses nextest's times, or runs through Crucible's executor when the run would use cargo. |
| `--order-by <order>` | `default`, `reverse`, `random`, `defects`, `duration` or `size`. Any but `default` runs each test alone through Crucible's executor. |
| `--random-order-seed <N>` | The seed for `--order-by random`, so an order can be replayed. A random run prints its seed in the executor line. |
| `--repeat <N>` | Run every selected test N times, pass or fail, through Crucible's executor. |

### Selecting tests

Every test has an id, the way Cargo runs it: `<package>/<target>::<name>`, `<target>` being
`lib`, `bin:<n>`, `test:<n>`, `example:<n>`, `bench:<n>`, `doc` or `md`
(`app/lib::cart::tests::adds`). `--list-tests-json` gives each test's id, file and line: a
unit or integration test's are read from its sources, the `fn` keyword's line; a doctest's and
a Markdown test's are in their names; a runner's tests carry the file the runner names.

`cargo crucible src/cart.rs:42` runs the test declared on the last test line at or above 42,
when `src/cart.rs:42` is not itself a path. A line above the file's first test stops the run,
exit 2.

A group, a size and a todo are marked with an attribute rustc drops, so no crate is needed:

```rust
#[test]
#[cfg_attr(any(), crucible(group = "db", todo, assignee = "ana", issue = "#7"))]
fn checkout() {}
```

On a `mod`, the mark applies to every test inside. A test ignored for `todo` or `wip`
(`#[ignore = "todo: wire the cart"]`) is a todo too.

The selectors run the tests they select, each target once: `cargo test -p <package> --<target>
-- --exact <names>`, or nextest's equivalent. A doctest's and a Markdown test's names go as
filters, since rustdoc's names match nothing under `--exact`; a Markdown name goes as its line's
word, `N)`, which also selects a test of that document whose line ends in the same digits. A
runner's tests are selected by its suite name. `--group`, `--run-test-id` or
`--test-files-file` with runner suites alone is an error that names both.

| Option | Meaning |
|---|---|
| `--list-tests-json` | List the selected tests as one JSON document, `{"version":1,"tests":[{"id","file","name","line"}]}`. |
| `--testsuite <suite,...>` | Run only these suites: `lib`, `bin:<n>`, `test:<n>`, `example:<n>`, `bench:<n>`, `doc`, `md`, or a runner's name. |
| `--exclude-testsuite <suite,...>` | Never run these suites; exclusion wins over `--testsuite`. |
| `--group <group,...>` | Run only tests marked with one of these groups. |
| `--exclude-group <group,...>` | Never run tests marked with one of these groups; exclusion wins. |
| `--run-test-id <id>` | Run the test with this id, as `--list-tests-json` gives it. Repeatable. |
| `--test-id-filter-file <file>` | Run the ids listed in the file, one per line, `#` starting a comment. |
| `--test-files-file <file>` | Run the tests declared in the files listed, one per line, absolute or relative to the working directory. |
| `--list-suites` | List the test suites. |
| `--list-groups` | List the groups the tests are marked with. |
| `--todos` | List the todo tests: the open work. `--assignee <name>` and `--issue <id>` narrow it. |

No file is ever passed to `cargo test` as a name filter. Cargo would silently match nothing,
which is the false green this project exists to avoid.

## 5. Checks

Checks run after the tests and add a step to the same report. The Laravel pass is the default
when the project depends on `laravel-rust` and has `src/app.rs`; the rest are opt-in:

| Check | Command |
|---|---|
| `cpd` | `cargo cpd --format json`, plus the same `--changed=<ref>` when one was selected |
| `fmt` | `cargo fmt --all -- --check` |
| `clippy` | `cargo clippy --workspace --all-targets -- -D warnings` |
| `coverage` | `cargo llvm-cov clean --workspace`, `cargo llvm-cov --workspace --no-report`, then its LCOV line totals |
| `mutants` | `cargo mutants --workspace`, after coverage, with PHP's score and verdict (plus `--in-diff` of the change when `--changed` was selected) |
| `typecheck` | `cargo check --workspace --all-targets` |
| `laravel` | In-process syntax analysis; requires a `laravel-rust` dependency |

`coverage` and `mutants` are integrations, not reimplementations, and are opt-in; both can be
much slower than the tests themselves.

The coverage step's detail is the line total, `lines 80.00% (16/20)`, each line counted once as
in llvm-cov's LCOV and Cobertura (D-035). `--min <percent>` fails the step below that line
coverage and asks for the check by itself. The number judged is the one printed, floored at two
places as in PHP: 2 of 3 lines read `66.66%` and fail `--min 66.67`, and an uncovered line never
reads 100%. A scope with no executable line fails.

llvm-cov reads the profiles with rustc's own `llvm-cov` and `llvm-profdata`, which rustup's
`llvm-tools-preview` installs. A rustc without them, such as Homebrew's `rust` or a Linux
distribution's, gets the first pair whose LLVM major version is the one `rustc -vV` names, from
the PATH, Homebrew's `llvm` on macOS or Linux, or the versioned `/usr/lib/llvm-23/bin` of Debian
and Ubuntu and `/usr/lib64/llvm23/bin` of Fedora (D-061). `LLVM_COV` and `LLVM_PROFDATA`, when set, are used as they are.

`--coverage-branch` adds llvm-cov's branch total, `lines 80.00% (16/20), branches 75.00% (3/4)`,
and branch data in every report file; each operand of `&&` and `||` is a branch of its own, and
`--min` stays a line floor (D-036). llvm-cov collects branches only on a nightly toolchain:
Crucible uses the default toolchain when it is a nightly, `cargo +nightly` when rustup has one,
and otherwise errors with `rustup toolchain install nightly --component llvm-tools-preview`.
`--coverage-condition` collects rustc's condition outcomes on the same toolchain and names them
`conditions` in the detail (D-055).

`--path-coverage` adds the path total, `lines 84.84% (28/33), paths 50.00% (8/16)`, on any
toolchain (D-060). rustc has no path instrumentation, so Crucible measures paths itself: it
reads each function with `syn`, copies the workspace into `target/crucible-paths/`, inserts a
recorder at every decision, and runs `cargo test --workspace --tests` on the copy. A path is
one route through a function: an arm at each `if`, `match` and `let … else`, either outcome of
`&&`'s and `||`'s left operand, `?`'s value or error, and each loop skipped or taken once
around. A call covers the path its first iteration of each loop takes. The total leaves out
test code, `const fn`, closures (code of their own), proc-macro and `#![no_std]` packages, and
functions llvm-cov did not measure. `--min` stays a line floor.

`--coverage-cobertura <file>`, `--coverage-html <dir>` and `--coverage-text <file>` write
llvm-cov's own reports from the same instrumented run, creating missing parent directories, and
each asks for the coverage check. PHP's bare `--coverage-text` prints to the terminal; here the
console holds Crucible's report, so it takes a file. `--coverage-lcov <file>` writes LCOV, which
PHP does not offer but most CI coverage services read.

`--coverage-clover <file>` and `--coverage-openclover <file>` write PHP Crucible's Clover and
OpenClover documents, which llvm-cov does not produce: Crucible builds them from llvm-cov's line
hits of the same run and a reading of each source file (D-039). Every `fn` is a method, named by
its path in the file (`Counter::bump`), entered when a line of it ran and covered when every
line did, with its complexity and, in Clover, its CRAP index; closures count toward the
function they are in. A CRAP index or a percentage prints as PHP prints it: two places, then
no trailing zero, so `1`, `37.5`, `85.71`. Rust has no classes,
so `classes` is 0. A function not compiled for this target has no measured line and is not
reported. Branch counts fill `conditionals` under `--coverage-branch`.

`--coverage-crap4j <file>` writes PHP Crucible's Crap4J document over the same methods (D-040):
each with its CRAP index, complexity and coverage, and PHP's threshold of 30 for the crappy
count and load. `className` is the path the function sits in (`Counter`, `tests`), empty at the
top of a file. The timestamp is UTC.

`--coverage-xml <dir>` writes PHPUnit's coverage XML (D-051): `index.xml` with the build, the
totals and a `<file>` per source, and one document per source named by the SHA-1 of its path.
Each document lists its functions as `<function>` with their CRAP index, the lines that ran
with their counts, and the source as tokens per line. Rust has no classes, so every `fn` is a
function and `classes` and `methods` are 0. llvm-cov counts no test per line, so a line carries
its count and no `<covered by>`.

The mutants step asks for the coverage check and runs after it, as PHP's `mutate` needs
coverage first. Its detail is PHP's score: detected (caught plus timed out) over covered (those
plus missed), printed as PHP prints its MSI, `MSI 81.8% over 11 covered mutants (9 caught, 0 timed
out, 2 missed; 5 not covered)`. A missed mutant on a line llvm-cov counted 0 times is not
covered and left out; an unviable mutant does not compile and is not judged. The step fails, as
PHP's does, only when a covered mutant was
missed: a timeout or an uncovered mutant alone passes, although cargo-mutants exits 2 or 3.
With `--changed`, Crucible writes the change, untracked files included, as one diff to
`target/crucible/changed.diff` and cargo-mutants mutates only the lines it touches.

A rerun resumes an interrupted run (D-052): when the workspace's Rust and Cargo files and the
`--changed` diff are unchanged, Crucible passes cargo-mutants' `--iterate`, keeps the previous
outcomes in the score and reports the same MSI over the whole set. If any source or test changed,
every mutant runs again, rather than only the edited file's.

cpd stays the detector. Crucible reads the `schema_version: 1` JSON summary for the step detail
and falls back to the raw tail when the schema is unknown; it does not import cpd's scanner or
duplicate its rules. The same `--changed` ref is passed to cpd, so both tools filter the same
change while cpd still matches against the whole project.

`laravel` is the first framework-aware check. It is syntax-level and experimental: it does not
replace Clippy, and it needs the project to depend on `laravel-rust`. It currently reports:

- a route handler that is not a function in the project;
- a `METHOD /uri` registered twice (parameter names are normalized, `any` conflicts with
  every method, and literal `.prefix(...)` groups are composed; a dynamic prefix skips the check);
- a `.rs` file under `src/` that no `mod` line reaches;
- a public CRUD handler in `http::handlers` that no route or `resource!` registers;
- a route file whose `routes` function no builder registration (`routes`, `web`, `api`,
  `channels`) reaches;
- a `route("module::handler")` string in a template that does not resolve to a function;
- a `view("name")` string with no matching file under `resources/views`;
- two `#[command("name")]` functions with the same command name;
- an `extends`, `include`, `import` or `from` template target with no matching file.

Rules can be ignored in Cargo metadata. The step still reports how many findings it suppressed:

```toml
[package.metadata.crucible.laravel]
ignore = ["view-missing"]
```

`[workspace.metadata.crucible.laravel]` works too; the two lists are combined. An unknown rule is
an error, not a silent no-op. `cargo crucible --rules` lists the names and what each reports;
`--explain <rule>` prints one. Neither reads the project.

A missing tool or a non-zero exit is a failed step, not a silent pass. The design allows more
framework checks later without changing the report shape.

### Check plugins

A tool can wire itself in through Cargo metadata; no separate config file is needed. This is the
check-plugin surface: any tool that can be invoked as an argv and speak one of the formats below
is compatible. cpd is the reference plugin; it stays a separate crates.io tool and Crucible reads
its `schema_version: 1` JSON. The built-in `--check cpd` is the same contract without config.

```toml
[package.metadata.crucible.checks.cpd]
argv = ["cargo", "cpd", "--format", "json"]
format = "cpd-json"
changed = true
timeout = 300
```

cpd is not a dependency. Install it where you want the check:

```bash
cargo install cargo-cpd
```

Use `[workspace.metadata.crucible.checks.<name>]` for a workspace; a root-package entry with the
same name wins. Configured checks run after the tests, in addition to explicit `--check` names.

The formats are `exit` (exit code only), `cpd-json` (cpd schema 1) and `crucible-json`:

```json
{"schema_version":1,"findings":[{"rule":"route-handler","file":"src/routes.rs","line":12,"message":"missing"}]}
```

`changed = true` appends `--changed=<ref>` when one was selected. `timeout = <seconds>` stops a
check that runs past its deadline; the step fails with `timed out after Ns`, and the whole process
group is stopped so a hung build cannot outlive the run. Omit it for no limit. `working_dir =
"<dir>"` runs the check in a directory relative to the root; one that is absolute, leaves the root
or does not exist is a configuration error. A configuration error, like a manifest that does not
parse, refuses the run before any test runs: the report holds the `config` step alone and the exit
is 2 (D-059). Crucible also sets `CRUCIBLE_ROOT`, `CRUCIBLE_CHANGED_REF`, `CRUCIBLE_PACKAGES`, `CRUCIBLE_CHANGED_FILES` and
`CRUCIBLE_RELATED_FILES`; the arrays are JSON.

The tool reports facts; Crucible owns the verdict, message and exit code. There is no dependency
in either direction.

## 6. Reports

One `Report` is rendered several ways. They all carry the same command, selection, steps,
outcomes, exit codes and durations:

| Format | For | Shape |
|---|---|---|
| `human` | A person | A heading, the selection, each step with its detail, one result line |
| `agent` | An agent | One line per step plus one summary, with escaped detail |
| `json` | A tool | The same report as a JSON document |
| `markdown` | A review or archive | A Markdown document with a step table and the failure detail |
| `junit` | CI | JUnit XML, one test case per step |
| `sarif` | Code scanning | SARIF 2.1.0, one result per failed or errored step |
| `ndjson` | A stream | One versioned event per line: run, step, summary |
| `pdf` | Print or archive | A plain, deterministic PDF using the built-in Courier font |

Findings are structured data: `rule`, `file`, `line`, `message`, `severity`. The `agent` format
adds one `FINDING` line per finding; JSON carries the array; SARIF maps each finding to a physical
location; JUnit includes it in the failure text; PDF prints it.

Exit codes:

| Code | Meaning |
|---|---|
| `0` | Every step passed |
| `1` | A step failed |
| `2` | The run could not proceed: metadata, git, or an invocation error |

By default a failed step fails the run, and so does a run that ran no test, as in PHP Crucible
(D-033, D-057): the tests, doctests and Markdown tests together ran none, and an
`empty-test-suite` step fails. `--no-fail-on-empty-test-suite`, or its alias
`--do-not-fail-on-empty-test-suite`, passes that run. An exit-policy option promotes something
else:

| Option | Adds a failed step when |
|---|---|
| `--fail-on-empty-test-suite` | the run ran no test (`empty-test-suite`); the default |
| `--fail-on-flaky` | a test passed only on retry (`flaky`); only nextest retries, and a flaky run exits 0 |
| `--fail-on-skipped` | a selected test or doctest is ignored (`skipped-tests`), PHP's skip as Rust's `#[ignore]` |
| `--fail-on-all-issues` | any of the above: turns on every fail-on option |

An ignored test is not a test that ran. `--fail-on-skipped` counts the ignored tests the run
selected, after its packages, `FILTER`, shard and exclusions: cargo from libtest's `N ignored`,
nextest from `cargo nextest list --run-ignored only` with the same selection, since its run
counts filtered-out tests as skipped too. Libtest has no risky, incomplete, deprecation, notice or
warning outcome, so PHP's options for those have no Rust counterpart.

`--stop-on-failure` stops the test run at the first failure, at the runner's granularity (see
Execution); the run still fails as usual.

An agent step looks like:

```text
STEP name=tests outcome=pass exit=0 duration_ms=143
STEP name=cpd outcome=fail exit=1 duration_ms=98 detail="a clone at src/cart.rs:41"
SUMMARY status=failed steps=2 failed=1 errored=0 missing=0
```

The JSON form carries the command, the selected files and packages, and the steps with their
outcome, exit code, duration and optional detail.

A single format can be redirected:

```bash
cargo crucible --format markdown > report.md
cargo crucible --format junit > junit.xml
cargo crucible --format sarif > report.sarif
cargo crucible --format ndjson > events.ndjson
cargo crucible --format pdf > report.pdf
```

`--report <format=path>` writes an extra report to a file while the console keeps `--format`.
It is repeatable and creates the parent directory:

```bash
cargo crucible --format agent --report junit=target/crucible-junit.xml \
  --report sarif=target/crucible.sarif
```

`--report` conflicts with `--list`; a listing is not a report.

#### Report, subscriber and progress-view plugins

A plugin is a program in any language, as a check is (D-050), configured under
`[package.metadata.crucible.plugins.<name>]` or the workspace's table, a package's entry
replacing the workspace's:

```toml
[package.metadata.crucible.plugins.html]
kind = "report-format"
argv = ["python3", "tools/html.py", "{output}"]
description = "A one-page summary"

[package.metadata.crucible.plugins.dots]
kind = "progress-view"
argv = ["./tools/dots.sh"]
```

| Kind | Fed | Chosen with |
|---|---|---|
| `report-format` | the finished report's JSON on standard input; writes the file `{output}` names | `--report <name>=<file>` |
| `subscriber` | the live event stream (`--log-events-json`'s lines) on standard input; its output is discarded | `--subscriber <name>`, repeatable |
| `progress-view` | the live event stream on standard input; its standard output replaces the progress and the printed report | `--view <name>` |

A plugin with the name of one of Crucible's report formats or views replaces it. A report-format
plugin that exits non-zero fails the run with its standard error. Crucible closes a subscriber's
or view's input when the run finishes and waits for it.

`cargo crucible extensions` lists every report format, subscriber, progress view, check and
runner, with whether its program is found and what is missing; `--key <name>` shows one, and
`--format json` gives the listing as JSON.

```text
KIND           KEY    DESCRIPTION              AVAILABLE  REQUIREMENTS
report-format  junit  JUnit XML                yes        -
report-format  html   A one-page summary       yes        python3
subscriber     gone                            no         missing: no-such-program
```

`--list` is a listing, not a run, so it supports `human`, `agent` and `json`; the file writers
are for a completed report. The PDF is plain Courier text on A4 pages, with no timestamps and no
external font or PDF dependency, so the same report produces the same bytes.

### TeamCity, testdox and the OTR log

Readers of the same events as the event stream (D-049), in PHP Crucible's shapes:

| Option | Meaning |
|---|---|
| `--teamcity` | Replace the progress output with TeamCity service messages: a `flowId` on each, a suite per file, `locationHint` to each test's file and line. |
| `--testdox` | Replace the progress output with the testdox documentation: each file's tests as sentences, `[x]` for a pass. |
| `--testdox-text <file>` | Write the testdox documentation as text. |
| `--testdox-html <file>` | Write the testdox documentation as an HTML page, with an OK, FLAKY or FAILED badge. |
| `--testdox-summary <file>` | Write the testdox tally alone. |
| `--log-otr <file>` | Write an Open Test Reporting event log in the core schema. |

A test is grouped under its file where Crucible knows it (D-045), else under its module, and
named as a sentence in testdox (`adds_two_lines` reads `Adds two lines`). `--teamcity` and
`--testdox` take the place of the progress output and the printed report; `--report` files are
still written. Crucible observes a test when it finishes, so a TeamCity test starts and finishes
together and carries no duration, and an OTR test's `started` and `finished` share a time.

### Event stream

`--log-events-json <file>` writes the run's events while it happens, one NDJSON line each, in PHP
Crucible's envelope: `{"ver":1,"event":…,"ts":…,"seq":n,…}`, `seq` gapless from 1 (D-034).
`--log-events-text <file>` writes the same stream as `seq event` lines, and
`--log-events-verbose <file>` adds each payload field as `key=value`. The parent directory is
created; the targets combine with any `--format`, `--report` and the live view.

| Event | Payload |
|---|---|
| `run:start` | `crucible`, the version; always first |
| `test:finish` | `id`, `outcome` (`pass`, `fail`, `skip`) for each test the runner reports |
| `step:finish` | `name`, `outcome`, `duration` in seconds, `reason` when the step has a detail |
| `run:finish` | `duration` in seconds and `counts` of `pass`, `fail`, `skip`; always last |

Cargo reports an ignored test as a `skip`; nextest at its default status level reports none.
`test:start`, `test:output` and suite events are not written: neither runner prints them where
Crucible reads. `--format ndjson` is different: the finished report, rendered once at the end.

### Reproducible output

`--reproducible` leaves out what the run's timing decides in what is written for machines, so
two runs of the same code write the same bytes and `cmp` answers whether behaviour changed
(D-041, PHP Crucible's D-138):

- `agent`, `json`, `ndjson`, `markdown`, `sarif` and `pdf` carry no step duration; the key or
  column is left out, never written as `0`. The tool output a step quotes loses its times
  (`finished in 0.03s`, cargo's `Finished … in 0.25s`, rustdoc's `all doctests ran in …`,
  nextest's `[ 0.046s]`, `(k/n)` and run ID), the panicking thread's id, and the random
  directory rustdoc compiles a doctest in (`/tmp/rustdoctestBMjsiM/`).
- The event stream, Clover, OpenClover, Crap4J and Cobertura are stamped with
  `SOURCE_DATE_EPOCH` (`SOURCE_DATE_EPOCH=$(git log -1 --format=%ct)`), or the epoch when it is
  unset. llvm-cov's HTML loses its `Created:` heading. The event stream keeps real durations.
- `human`, JUnit and the live view keep real times: `human` and the live view are the console,
  and to JUnit's readers a duration is a result. A `--report human=PATH` file is not
  reproducible; use one of the formats above.

### Markdown test files

A `*.crucible.md` file in a package's directory is a test file (D-043): every code block in it
is a test, Rust by default (a block tagged `text`, `sh` or another language is prose). Crucible
finds the files by their suffix and runs each with `rustdoc --test` in a `markdown` step after
the tests, linked with the package's library, dependencies and dev-dependencies, in the
package's directory, as Cargo runs doctests:

````md
# Deps

The library adds its helper's one to two.

```
assert_eq!(app::three(), 3);
assert_eq!(helper::one(), 1);
```
````

A test is named by its file, the heading above it and its line:
`app/tests/deps.crucible.md - Deps (line 5)`. Each block is its own program; share setup
through a function of the crate or rustdoc's hidden `# ` lines. `--list` lists them, and a
filter selects them as it selects doctests. rustdoc splits a filter on spaces and runs a test
any word matches, so select one with a fragment that has no space (`Deps`, `5)`).
`target`, hidden directories and a nested package's directory are not searched.

The `cpd` check reads them too. `cargo cpd` scans Rust, so Crucible compiles each
`.crucible.md` to the Rust it holds, every other line blank, in a folder of the run's own
beside a copy of what cpd reads, and scans that folder. A clone that touches a Markdown file
fails the check and is named at the Markdown's lines:
`src/lib.rs:1-7 = tests/copy.crucible.md:4-10`. With `--changed`, only a clone that touches a
changed file counts, as cpd's own `--changed` does.

### Runners for other languages

A block in another language runs through a runner configured for its tag (D-044), in
`[package.metadata.crucible.runners.<name>]` or the workspace's table. A runner that reads
standard input gets a document's blocks of its tag piped in, every other line blank, so a
failure's line is the Markdown's. A runner that cannot, Vitest among them, is a report
source: Crucible runs the tool's own tests as the tool defines them and reads its report, in a
step of its own name, each test named by the file the tool names for it.

```toml
[package.metadata.crucible.runners.js]
argv = ["node", "--input-type=module", "--test-reporter=junit", "{options}", "-"]
stdin = true
source = "[eval1]"
format = "junit"
filter = ["--test-name-pattern={}"]
skip = ["--test-skip-pattern={}"]

[package.metadata.crucible.runners.vitest]
argv = ["npx", "vitest", "run", "--reporter=json", "--includeTaskLocation", "--outputFile={results}"]
format = "vitest-json"
filter = ["-t", "{}"]
list = ["npx", "vitest", "list", "--json={results}"]
```

`format` is `vitest-json`, `junit` or `crucible-tests-json`. The result is read from standard
output, or from the file `{results}` names. `filter` and `skip` are argument templates, `{}`
the value, placed at `{options}` or last; an option with no template is not passed. `source`
is the name the runner gives piped code, so a failure's line is found in its text. A runner
that exits non-zero without reporting a failing test fails its step.

### Starting and reading

`cargo crucible --init` appends a starter table to the `Cargo.toml` in the current directory
(D-053): `[package.metadata.crucible]`, or `[workspace.metadata.crucible]` for a virtual
workspace, with a commented check to copy from. Everything above it is kept byte for byte,
comments and layout with it. A table already there is left alone, and the command exits 1.

`cargo crucible manual`, or `--manual`, prints this manual, built into the binary.

### Shell completion

`--completion <bash|zsh|fish>` prints the tab-completion script for the shell (D-042), generated
from the options themselves, aliases included, so it cannot offer one the binary rejects. It
completes `cargo crucible --…` and `cargo-crucible --…`:

```sh
eval "$(cargo crucible --completion bash)"      # ~/.bashrc; needs bash-completion 2.12+ for `cargo crucible`
eval "$(cargo crucible --completion zsh)"       # ~/.zshrc, after compinit
cargo crucible --completion fish > ~/.config/fish/conf.d/cargo-crucible.fish
```

fish's own cargo completion does not hand a subcommand over, so the fish script registers the
options on `cargo` after `crucible`; it is loaded from `conf.d`, not `completions`, for that
reason. The zsh script defines `_cargo-crucible`, the function cargo's zsh completion calls.

## 7. Laravel for Rust

Laravel for Rust already has a test shape:

- `#[laravel::test]` on a test function;
- an optional `Application` parameter, which gives the test a fresh application;
- `app = factory` to choose how that application is built;
- `laravel::testing::prelude`, including in-process HTTP requests and assertions;
- isolated services, database refresh, fakes and time travel, configured in `src/testing.rs`.

Today those tests run under `cargo test`, so `cargo crucible` already runs them. The
framework-aware adapter is the next decision: it will recognise the macro and the application
parameter, label unit versus application tests, and preserve the environment and database
lifecycle the framework provides.

What Crucible will not do:

- shadow `#[test]` or `#[laravel::test]`;
- replace the framework's harness or its testing prelude;
- infer a framework. The adapter is a separate crate and a declared dependency.

## 8. Adapters, not dialects

PHP Crucible's dialects differ in how a test is written (Pest, PHPUnit, inline). Rust's split is
different: it is the harness and the macro family.

| Family | Examples | Crucible's role |
|---|---|---|
| Native | `#[test]`, `#[should_panic]`, `#[ignore]`, doctests | Orchestrate Cargo/libtest |
| Framework | `#[laravel::test]`, `Application`, `app = factory` | Adapter; the framework keeps the macro |
| Composition | `rstest`, `proptest`, `insta`, `tokio::test` | Let them compose inside a test; report the outcome |
| Orchestrated | A suite with its own binary or harness | Run the real binary and fold its result |

There is no Rust Pest dialect planned. Rust tests are functions; a new functional vocabulary
would sit on top of a macro system that already has one, and it would not be drop-in with
`#[test]`.

## 9. Design record

The decisions live in `DESIGN.md`:

- **D-001** — the engine is the loop, not a second Rust test harness.
- **D-002** — selection starts at the package, then narrows.
- **D-003** — checks are steps in the same report.
- **D-004** — human, agent and JSON, 0/1/2.
- **D-005** — the core is framework-agnostic.
- **D-006** — the site and its documents live in this repository.
- **D-007** — Markdown, JUnit, SARIF and NDJSON are readers of the same report.
- **D-008** — a selection is a ref, or the working tree.
- **D-009** — clippy and fmt are checks beside cpd.
- **D-010** — related files and the last failed run are selections too.
- **D-011** — cpd stays the detector; Crucible reads its versioned JSON.
- **D-012** — nextest is an executor, not a second report.
- **D-013** — the PDF is a deterministic, dependency-free report view.
- **D-014** — the doctor is a report of required and optional tools.
- **D-015** — watch is a polling loop over the same selection and report.
- **D-016** — coverage and mutation are external checks, not engines.
- **D-017** — the Laravel check is the first in-process syntax pass.
- **D-018** — tools wire in through Cargo metadata and a process contract.
- **D-019** — a finding is structured data.
- **D-020** — one published package, depending on `laravel-rust`.
- **D-021** — nextest adds a doctest step; typecheck is an explicit check.
- **D-022** — a configured check can have a deadline.
- **D-023** — route groups are composed for duplicate detection.
- **D-024** — an analysis-only run is a first-class mode.
- **D-025** — a rule ignore is explicit and counted.
- **D-026** — extra report files are written next to the console stream.
- **D-027** — test parallelism and build jobs are pass-through options.
- **D-028** — the live view is POSIX-first and dependency-free.
- **D-029** — the map reads the live test stream, not the report.
- **D-030** — fullscreen owns the alternate screen, raw mode owns the keys.
- **D-031** — the Laravel rules list and explain themselves.
- **D-032** — an exclusion filter is passed through as libtest's `--skip`.
- **D-033** — the exit policy is PHP Crucible's, where Rust has the event.
- **D-034** — the live event stream is PHP Crucible's, for the events Crucible observes.
- **D-035** — coverage and mutation report PHP Crucible's numbers, read from the tools.
- **D-036** — branch coverage is PHP Crucible's `--coverage-branch`, on the toolchain that has it.
- **D-037** — a missing tool is `missing`, not a failure and not an error.
- **D-038** — Crucible reads tools' output without colour.
- **D-039** — Clover and OpenClover are PHP Crucible's documents, from llvm-cov's lines and `syn`.
- **D-040** — Crap4J is PHP Crucible's document, from the Clover methods.
- **D-041** — `--reproducible` is PHP Crucible's, for what Rust's run writes.
- **D-042** — `--completion <shell>` prints the shell completion script.
- **D-043** — a `.crucible.md` file is a test file, run by rustdoc.
- **D-044** — a `.crucible.md` block's tag names its runner; a runner that cannot read
  standard input is a report source.
- **D-045** — a test carries its file and line; the listing speaks JSON; a line runs its test.
- **D-046** — suites, groups, test ids, file lists and `--todos` select.
- **D-047** — Crucible owns the order, the repeat and the history.
- **D-048** — `--profile` lists the slowest tests with their share of the run.
- **D-049** — TeamCity, testdox and the OTR log are readers of the same events.
- **D-050** — report formats, subscribers and progress views are process plugins; `extensions` lists them.
- **D-051** — `--coverage-xml` writes PHPUnit's coverage XML; path coverage is D-060.
- **D-052** — resuming a mutation run, measured and back with the owner.
- **D-053** — `--init` writes a starter table; `manual` prints the manual.
- **D-054** — the history keeps Cargo's runs.
- **D-055** — condition coverage, on the toolchain that has it.
- **D-056** — the coverage documents follow PHP Crucible's D-217.
- **D-057** — a run that ran no test fails, as in PHP.
- **D-058** — HELP.md is held to the parser.
- **D-059** — a configuration that cannot be read refuses the run before its tests.
- **D-060** — path coverage is Crucible's own, read with `syn` and recorded in a copy.
- **D-061** — a rustc without llvm-tools gets the LLVM tools of its own LLVM version.

## 10. Current limits and next decisions

Not yet:

- the Laravel for Rust adapter;
- test-level impact selection (a change selects packages; the selectors of section 4 select
  tests);
- a custom harness or a `#[crucible::test]` dialect.

Those are decisions, not accidental omissions. The package-level selection is honest until a
dep-info or test-level measurement says otherwise.

## 11. Development

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

The workspace:

```text
crates/cargo-crucible  the one package: CLI, selection, analyzer, reports
```

The tests cover the report formats and exit codes, the changed-file to package mapping, the
workspace-file case, `--list` parsing and the cargo subcommand argument handling.

## 12. License

MIT. The Crucible name and logo are trademarks of Luciano Federico Pereira and are not covered
by the licence.
