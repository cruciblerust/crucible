# Crucible — Manual

**Status:** `1.8.1`. One tool for PHP, Rust and JavaScript: `cargo-crucible`, published on
crates.io. This manual describes what the binary does today, and marks the next decisions
separately. It is the document the website renders. Sections 3 to 8 are the Rust side, section 9
the PHP and JavaScript sides, section 10 what every side shares.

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

### One tool, three sides

Crucible 1.0 runs a PHP project's tests too, with the same binary (D-062). The PHP side brings
its own PHP runner, built in: a project's `.crucible.md` tests, and tests written for Pest, read
as Pest means them, with no PHPUnit or Pest installed (section 9). Crucible 1.2 adds the
JavaScript side (D-081): a `crucible.toml` that declares `js` runs the `js`/`ts` cells of
`*.crucible.md` documents on warm `node` workers with Crucible's own runner, or a runner that
speaks its protocol (legacy standalone `*.test.*`/`*.spec.*` files opt in with
`[scan] js` globs), in the same run, report and exit code. Every side shares the rules, the
event stream, the reports, the readers, the plugins and the live terminal map (section 10), so a
run reads the same in a terminal, in CI and to an agent.

That makes one tool for:

- a Rust project, through `cargo crucible`, as before;
- a PHP or Laravel project, through `cargo-crucible` in its root;
- a system made of both, each side run by the same tool and read the same way;
- moving a PHP application to Rust (Laravel to Laravel for Rust): the old suite and the new one
  run under one tool, with one report, one history and one exit policy, while the code moves.

### How a side is picked

| Command | Side |
|---|---|
| `cargo crucible ...` | Rust, always |
| `cargo-crucible ...` in a root with `crucible.md` or `composer.json` | PHP |
| `cargo-crucible ...` in a root with only `Cargo.toml` | Rust |
| `cargo-crucible ...` in a root with neither | PHP |

The root is `--root DIR`, else the working directory (D-063). A project with both a
`Cargo.toml` and a `composer.json` runs its Rust tests with `cargo crucible` and its PHP tests
with `cargo-crucible`.

## 2. Requirements and install

- Rust 1.99 or newer, with `cargo` on `PATH`.
- Git, for `--changed`. Without it, the run selects the whole workspace.
- `cargo-cpd` (optional), for `--check cpd`.

For the PHP side:

- PHP 8.4, 8.5 or 8.6, the `php` on `PATH` or the one `--php BIN` names (D-077). An older PHP
  refuses the run by name, before any test file runs.
- Xdebug or pcov (optional), for `--coverage`. An Xdebug loaded in another mode is switched to
  coverage mode; one not loaded is loaded by name (D-076).
- Node 22.15 or newer with the project's Vite and jsdom (optional), for JavaScript tests;
  the project's Playwright and its Chromium (optional), for browser tests.
- PHPStan, phpcpd-next (optional), for the checks a run declares.

From crates.io:

```bash
cargo install cargo-crucible
```

From a checkout:

```bash
cargo install --path crates/cli
```

From the Git repository:

```bash
cargo install --git https://github.com/cruciblerust/crucible cargo-crucible
```

Each installs the `cargo-crucible` binary, so Cargo exposes it as `cargo crucible`. The same
binary is the PHP side: run `cargo-crucible` in a PHP project's root.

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

`--view auto` and `--view map` draw the shared map inline on an interactive terminal that
redraws (D-082): one cell per test (pending, passed, failed, skipped), the running test, elapsed
and remaining time, the wall clock, a progress bar and, for a suite larger than the map, pages.
The total is the test count the run's history holds for the selected files; a file new to the
history lets it grow. After an inline map the passed tree stays, then the problems and counts,
then the verdict last. `map-fullscreen` uses the alternate screen and restores the scrollback on
exit; `plain`, `console` and `console-fullscreen` keep the plain report alone. The map describes a
test run; a checks-only run (`--no-tests`) reads better in `--view console`. Any other `--view`
runs a declared progress-view plugin. The UI lives in `crucible-ui` and is shared by PHP,
JavaScript and Rust runs; it is POSIX-first, adds no dependency, and never runs under CI, in a
pipe, with `TERM=dumb` or on a terminal narrower than 40 columns; those keep the plain report. An
explicit `--view` needs `--format human`.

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
- `--last-failed` reads `<cacheDirectory>/last-failed.json` (default `target/crucible`). A passing run clears it; a failing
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
outcomes and last duration in `<cacheDirectory>/history.json`. Libtest prints no test's time on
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
`<cacheDirectory>/changed.diff` and cargo-mutants mutates only the lines it touches.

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

Rules can be ignored in `crucible.toml` (`[rust.laravel] ignore = [...]`); when no file exists, the Rust
side falls back to Cargo metadata (`[package.metadata.crucible.laravel]`, and the workspace's
table, whose lists are combined). The step still reports how many findings it suppressed:

```toml
[rust.laravel]
ignore = ["view-missing"]
```

An unknown rule is
an error, not a silent no-op. `cargo crucible --rules` lists the names and what each reports;
`--explain <rule>` prints one. Neither reads the project.

A missing tool or a non-zero exit is a failed step, not a silent pass. The design allows more
framework checks later without changing the report shape.

### Check plugins

A tool can wire itself in through `crucible.toml` (`[checks.<name>]`); when no file exists, the
Rust side falls back to Cargo metadata (`[package.metadata.crucible.checks.<name>]` and the
workspace's table, a root-package entry winning over a workspace entry of the same name). This is
the check-plugin surface: any tool that can be invoked as an argv and speak one of the formats
below is compatible. cpd is the reference plugin; it stays a separate crates.io tool and Crucible
reads its `schema_version: 1` JSON. The built-in `--check cpd` is the same contract without
config.

```toml
[checks.cpd]
argv = ["cargo", "cpd", "--format", "json"]
format = "cpd-json"
changed = true
timeout = 300
```

cpd is not a dependency. Install it where you want the check:

```bash
cargo install cargo-cpd
```

Configured checks run after the tests, in addition to explicit `--check` names.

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
`crucible.toml`'s `[plugins.<name>]`; the Rust side falls back to Cargo metadata
(`[package.metadata.crucible.plugins.<name>]` or the workspace's table, a package's entry
replacing the workspace's) when no file exists:

```toml
[plugins.html]
kind = "report-format"
argv = ["python3", "tools/html.py", "{output}"]
description = "A one-page summary"

[plugins.dots]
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
`crucible.toml`'s `[rust.runners.<name>]`; the Rust side falls back to Cargo metadata
(`[package.metadata.crucible.runners.<name>]` or the workspace's table) when no file exists. A
runner that reads standard input gets a document's blocks of its tag piped in, every other line
blank, so a failure's line is the Markdown's. A runner that cannot, Vitest among them, is a report
source: Crucible runs the tool's own tests as the tool defines them and reads its report, in a
step of its own name, each test named by the file the tool names for it.

```toml
[rust.runners.js]
argv = ["node", "--input-type=module", "--test-reporter=junit", "{options}", "-"]
stdin = true
source = "[eval1]"
format = "junit"
filter = ["--test-name-pattern={}"]
skip = ["--test-skip-pattern={}"]

[rust.runners.vitest]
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

### Project configuration

Every side reads per-project configuration from `crucible.toml` at the project root,
falling back to `tests/crucible.toml`. `--config FILE` names another file and `--no-config`
ignores those files and Cargo metadata, leaving the built-in defaults. When no file exists,
the Rust side still reads Cargo metadata (`[package.metadata.crucible]` /
`[workspace.metadata.crucible]`) as a fallback.

The file is one TOML table shared by PHP, JavaScript and Rust, checked against the shipped
config schema (`crates/rules/schema/config.schema.json`). Shared keys live at the top level
(`cacheDirectory`, `tests`, `[scan]`, `[checks]`, `[plugins]`); each side owns its table:
`[php]`, `[js]`, `[rust]`. Each side reads its own table and ignores the other sides', so one
file serves a project of any side or a mix. Every file is validated against the JSON Schema
before the run starts; an unknown key or an old shape refuses the run and points at
[BREAKING-CHANGES.md](https://github.com/cruciblerust/crucible/blob/main/BREAKING-CHANGES.md), which lists the mechanical replacements from the
flat shape.

```toml
#:schema https://cruciblerust.github.io/crucible/schema/config.schema.json
cacheDirectory = ".temp/crucible"   # default: target/crucible on Rust, .crucible.cache on PHP/JS
tests = ["tests"]

[scan]
php = ["app/**/*.php"]              # legacy inline PHP tests
js = ["**/*.test.*", "**/*.spec.*"] # standalone JavaScript test files

[php]
bootstrap = "vendor/autoload.php"
declare = ["phpunit"]
source = ["app"]

[php.ini]
memory_limit = "1536M"

[js]
runner = "built-in"                 # or a name from [js.runners.<name>]

[rust.runners.js]
argv = ["node", "-"]
format = "junit"

[checks.cpd]
argv = ["cargo", "cpd", "--format", "json"]
format = "cpd-json"
```

`cargo-crucible schema config` prints the config schema, `cargo-crucible schema frontmatter`
the frontmatter schema, and the MCP tool `crucible_schema` (`{"kind":"config"}` or
`"frontmatter"`) returns the same; both are also published under
`https://cruciblerust.github.io/crucible/schema/`.

`cacheDirectory` is relative to the project root unless absolute. On the Rust side it holds
`history.json`, `last-failed.json`, `mutants-fingerprint`, `mutants-previous.json` and
`changed.diff`; on the PHP side the run's cache and lock folders.

### Starting and reading

`cargo crucible --init` writes a starter `crucible.toml` into the project root (D-053) with a
commented check to copy from. A file already there is left alone, and the command exits 1.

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

## 9. The PHP side

`cargo-crucible` in a PHP project's root runs its tests with Crucible's own PHP runner, built
into the binary and run by the project's `php` (D-064). No PHP Crucible, PHPUnit or Pest is
installed or called.

```bash
cargo-crucible
cargo-crucible tests/Unit
cargo-crucible --changed
cargo-crucible --related app/Models/User.php
cargo-crucible --filter 'creates a user'
cargo-crucible --coverage
cargo-crucible --format agent
cargo-crucible --report junit=junit.xml --testdox
cargo-crucible --order-by defects
cargo-crucible --root path/to/app --php php8.4 --jobs 4
```

Each PATH is a test file or a folder under the root, `tests` by default. Each file runs in a `php`
of its own, `--jobs` at once (the machine's cores by default), the largest files first. The run
names each test that neither passed nor skipped, with its message, then the counts.
`--events FILE` writes the whole run as one event stream. What the PHP side keeps between runs
lives in `.crucible.cache` under the root by default (D-069); `crucible.toml` may set
`cacheDirectory = ".temp/.crucible.cache"` and `tests = ["tests"]` instead. `--config FILE` reads
another configuration file and `--no-config` ignores configuration, leaving the defaults. Every
option is in HELP.md, "PHP options".

### What a run declares

Every side reads the project's configuration from `crucible.toml` at the project root, falling
back to `tests/crucible.toml`; `--config FILE` names another TOML file. Nothing is inferred from
what the project installs; without a file a run declares nothing. The run's first line, and its
`run:start` event, say what it declared.

```toml
[php]
bootstrap = "vendor/autoload.php"
declare = ["phpunit"]
source = ["app"]

[php.ini]
memory_limit = "1536M"
```

Shared keys and the side tables:

| Key | What |
|---|---|
| `cacheDirectory` | the cache folder, relative to the root unless absolute (shared) |
| `tests` | the default test paths when the command line names none, e.g. `["tests"]` (shared) |
| `scan` | explicit legacy discovery globs (shared): `php = ["app/**/*.php"]` scans matching `.php` files for `#[Check]`/`@crucible` inline tests; `js = ["**/*.test.*", "**/*.spec.*"]` discovers matching standalone JavaScript files. Absent means Markdown `*.crucible.md` documents only |
| `checks` | what every run checks before its tests, by name (D-071) (shared); `[checks.name]` names one tool: `command` with an argv, `phpstan` with its configuration and optional `memoryLimit` (for example `"1G"`, passed to PHPStan as `--memory-limit`), or `phpcpd` with its paths, `clones` and optional settings. The Rust side's `[checks.name]` uses `argv` and `format` from the same table; each side reads its own entries |
| `plugins` | the report-format, subscriber and progress-view plugins, as section 6 describes them: `[plugins.name]` with `kind` and `argv` (shared) |
| `[php] bootstrap` | the PHP file loaded before each test file; one not there refuses the run |
| `[php] declare` | the foreign names the runner answers (`phpunit`, D-065) |
| `[php] source` | the folders of code the project owns, which arch rules and `--observe-types` read |
| `[php] ini` | the PHP settings each test file's `php` starts with; a TOML table of name = value |
| `[php] environment` | files the application reads as its environment; a change to one runs everything |
| `[php] coverage` | the targets `--coverage` judges, by name: `[php.coverage.Auth]` with `path = "app/Auth"` and `min = 100` |
| `[php] impact` | a folder or file the class graph cannot see, and the test paths a change under it selects: `[php.impact] resources = ["tests/Browser"]` |
| `[php] browser` | drive a Chromium-based browser with Playwright (default) or the experimental native CDP backend; a page's requests are answered by this class in the test's process: `[php.browser] requestHandler = "Tests\\Browser\\Handler"`; `backend = "cdp"` selects native CDP, optional `executable` names the browser binary, `headed = true` shows its window, `devtools = true` opens developer tools (implying headed), and `endpoint` names a remote `ws://`/`wss://` CDP endpoint (D-067, D-103) |
| `[js]` | run the `js`/`ts` fences in `*.crucible.md` on Crucible's own runner (`runner = "built-in"`, the default) or a named worker (`runner = "vc-test"` with `[js.runners.vc-test] script = "scripts/vc-test/cli.mjs"`, optional `node`) (D-081, D-101); its test options are in the table below |
| `[rust]` | the Rust side's `[rust.laravel]` ignore list and `[rust.runners.<name>]` Markdown block runners |

A key a side does not know refuses the run, so a misspelled declaration never passes as none.
A `crucible.md` in any folder, the root included, is a scope, not the run's configuration; a
`php` fence there is read as every scope's is. A root `crucible.md` that still carries old
declaration keys (`bootstrap`, `source`, `js`, `checks`, `typeTests`, ...) is warned about on
stderr, pointing to `crucible.toml`; the keys are no longer read as run configuration.

### Experimental native browser

Set `backend = "cdp"` in `[php.browser]` to drive an installed Chromium-based browser
(Chrome, Chromium, Edge, Brave, Vivaldi or Opera) directly from Rust instead of using the
project's Playwright. Crucible looks for those browsers on `PATH` (and in `/Applications` on
macOS); `[php.browser] executable` names a specific binary (a relative path is resolved from the
project root), and `CRUCIBLE_CHROME` overrides it. Firefox removed CDP support, so it needs a
different transport. Each visit gets an isolated browser context and uses the same PHP request
handler. The browser runs headless and is closed with the run unless `[php.browser] headed = true`
(or `CRUCIBLE_BROWSER_HEADED=1`) shows its window for preview; `devtools = true` (or
`CRUCIBLE_BROWSER_DEVTOOLS=1`) also opens developer tools and implies headed. `[php.browser]
endpoint` (or `CRUCIBLE_CDP_ENDPOINT`) drives an already-running Chromium-family browser over its
CDP websocket instead of starting one, which also suits containers and browser grids.

The CDP backend is experimental, not a Playwright-compatible replacement: actionability remains
simpler than Playwright's (it checks visibility, enablement and hit-testing, but not full
stability or obscured-element checks), and unsupported keys report an error. Its own selector
engine reads CSS, `text=`, `text-is=`, `text-matches=`, `has-text=`, `label=`, `placeholder=`,
`alt=`, `title=`, `testid=`/`test-id=` (matching `data-testid`, `data-test` and `data-test-id`),
`id=`, `data-test=`, `data-testid=`, `xpath=`, `role=` with ARIA roles and accessible names (for
example `role=button[name="Save"]`, `role=checkbox[checked]`, `role=heading[level=2]`), and `>>`
chains (`form >> role=button[name="Save"]`). CSS, text, role, label and other selectors also
traverse open shadow roots. Role and name matching reads Chromium's own accessibility tree, so
selectors agree with what assistive technology sees. Use the default `backend = "playwright"`
where the rest of Playwright's semantics matter.

Keyboard input covers letters, digits, punctuation, named keys (`Enter`, `Tab`, `Escape`,
`Backspace`, `Delete`, `Insert`, `Home`, `End`, `PageUp`, `PageDown`, arrow keys, `F1`–`F24`,
and numpad keys), and modifiers (`Alt`, `Control`/`Ctrl`, `Meta`, `Shift`, `ControlOrMeta`).
`Page::keys()` and `Page::typeSlowly()` dispatch real key events; `Page::press()` presses a key
or chord on whatever has focus (native CDP only). `Page::fill()` sets inputs, textareas and
contenteditable elements. `Page::navigate()` accepts `waitUntil` (`commit`, `domcontentloaded`,
`load` or `networkidle`) and a timeout; `Page::waitFor()` accepts `attached`, `detached`,
`visible` or `hidden` and a timeout; `Page::waitForScript()`, `Page::waitForLoadState()`,
`Page::waitForReady()` and `Page::waitForNetworkIdle()` wait on conditions instead of fixed
sleeps. `Page::pause()` and its Playwright-named alias `Page::waitForTimeout()` remain available
for the rare case no condition fits, and keep serving the page's requests while they sleep.

Accessibility checks are available on a `Page`: `auditAccessibility()` returns `violations` and
`incomplete` findings, and `assertAccessible()` fails with the rule id, WCAG criterion, selector,
message, and HTML for each violation. Options are `rules` (only these rule ids), `exclude`, and
`includeIncomplete` (make `assertAccessible()` fail on items needing review too). The rules cover
language and viewport, images, button and link names, field labels, ARIA roles and references,
`aria-hidden` focus, duplicate ids, nested interactive controls, heading order, dialogs, frames,
main landmarks, positive `tabindex`, and colour contrast (with background images reported as
incomplete). `accessibilityTree()` wraps Chromium's AX tree and `ariaSnapshot()` renders it as a
readable role/name tree; `accessibleName()` and `assertAccessibleName()` read the AX name.
`assertReflows()` checks horizontal overflow at 320 px, `assertNoHorizontalOverflow()` checks the
current viewport, and `emulateMedia(['prefers-reduced-motion' => 'reduce'])` sets media features.
On native CDP, `focusTrail()` walks real Tab stops and `assertFocusVisible()` fails on a stop whose
computed style shows no indicator. The audit and snapshot scripts also run through the Playwright
backend for `auditAccessibility()` and `ariaSnapshot()`; `emulateMedia`, `focusTrail`, and
`assertFocusVisible()` need `backend = "cdp"`.

Chrome's sandbox stays enabled unless `CRUCIBLE_CHROME_NO_SANDBOX=1` is explicitly set; disabling
it is unsafe for untrusted pages. Browser speed gains have not been established for Crucible.

### Test files

A test file is Markdown, `*.crucible.md`. Its code is the lines inside `php` fences (D-208):
CommonMark fences of three or more backticks or tildes, up to three spaces of indent, whose info
string's first word is `php`; every other line is prose and runs as a blank line, so a line number
in an error is the Markdown's. A block's own leading `<?php` is blanked; `__FILE__` and `__DIR__`
are the Markdown file's.

A document may hold several test files (D-211). A heading with its own code is one; a fence whose
first non-blank line is `/** @file Name */` opens another under the same heading, and a fence
without one continues the open file. Anchors are lowercased slugs of the `@file` name, else the
heading, else `top`, with `-2`, `-3` on a repeat. Each test file compiles on its own, so its
`uses()` and prologue are its own, while functions and classes are shared in document order; its
top-level variables do not cross. The document runs as one group: its `beforeAll` hooks run in
document order at the start, its `afterAll` hooks after the last test, and a cell that cannot
compile is one errored `compile error` test while the other cells still run. A one-file document
keeps the ids it always had; with several, the id carries the anchor —
`tests/Cart.crucible.md#totals::adds` — and so does the snapshot name. `depends()` stays inside one
test file: a dependency on a duplicate name or in another test file is refused by name. A
document with a `Step` heading stays one cell, since its headings are steps, not file boundaries.

A document may open with a YAML frontmatter block (`---` at line 1, closed by `---` or `...`),
parsed by Crucible without a YAML dependency; its lines are blank in the compiled PHP, so line
numbers stay the Markdown's. Frontmatter is namespaced (D-101): engine controls live under
`crucible:` — `uses` (test case classes/traits), `datasets`, `group`, `skip` (true or a reason),
`alone`, `tags`, `refs`, `vars`, `fixtures`, per-anchor overrides under `cells`, `cache` and
`js_runner` — and arbitrary custom context lives under `meta:`. The frontmatter schema
(`crates/rules/schema/frontmatter.schema.json`) binds both: an unknown control or a top-level key
outside `crucible:`/`meta:` refuses the run. Frontmatter merges root `crucible.md` → ancestor
directory `crucible.md` scopes → document → `crucible.cells.<anchor>`; maps merge, lists and
scalars replace. JavaScript tests read it through `meta()`/the test context object (D-091); Rust
tests read the root `crucible.md` frontmatter as `CRUCIBLE_META_<UPPER_SNAKE>` environment
variables and as JSON at `CRUCIBLE_META_FILE` under the cache directory.

Tests read the merged context with `meta('key', $default)` (dotted keys read nested maps),
`$this->meta(...)`, or by naming a closure parameter after a `vars` key. `meta:` keys stay
available at the top level of the context; `crucible.vars` entries are promoted to top-level
names; `crucible.tags`/`crucible.refs` remain readable as `meta('tags')`/`meta('refs.ticket')`:

```yaml
---
crucible:
  uses: [Tests\TestCase]
  group: [fast]
  vars:
    source: src
    threshold: 3
  tags: [auth, "ticket:PROJ-123"]
  refs:
    ticket: PROJ-123
  cells:
    totals:
      skip: "work in progress"
      vars:
        source: totals
meta:
  owner: team
---
```

```php
it('reads context', function (string $source, int $threshold): void {
    expect($source)->toBe('src');
    expect(meta('refs.ticket'))->toBe('PROJ-123');
});
```

Run declarations live in `crucible.toml`, not in a `crucible.md`; a `crucible.md`'s frontmatter
is scope and test context only.

### Result cache and file locks

A full PHP run reuses a file's previous result when every input it depends on is byte-identical:
the test document, its `crucible.md` scopes, the files its class graph reaches and the files coverage
saw its tests run, the configuration (`crucible.toml`), bootstrap and environment files, the runner
version and PHP version.
Cached tests are reported as `cached`, not `pass`; only files whose tests all passed or skipped
(and at least one passed) are stored, and runs with filters, selection criteria, `path:line`,
coverage, observe-types, snapshots update, ordering or a browser are never cached. Frontmatter
`crucible.cache: false` opts a document out; `--no-cache` reads and writes nothing. The cache lives under
`.crucible.cache/file-results/`.

Before a test file runs, its worker takes an advisory lock in `.crucible.cache/locks/`. A second
Crucible run in the same workspace waits up to `--lock-timeout` seconds (default 300); once the
first finishes, the waiter reuses its fresh cache entry when the fingerprint matches, or runs the
file itself otherwise. A stale lock older than ten minutes is reclaimed.

### Shared memo and fixtures

Slow setup repeated by many files (the same database query, seeder or file load) can be computed
once per run and shared across parallel PHP workers:

- `memo($key, fn () => ...)` runs the closure in the first worker that asks for the key, while
  other workers wait on a file lock and read the serialized result. Values must serialize
  (`array`, scalars, plain objects). Keys live in the run's memo folder and are discarded when the
  run ends.
- Frontmatter `fixtures` declares named values computed the same way, read with `fixture('name')`:

```yaml
crucible:
  fixtures:
    admin-users:
      call: [App\Tests\Fixtures, 'adminUsers']   # class/function callable
    roles:
      command: [php, scripts/seed-roles.php]    # exit 0; stdout is the value
    config:
      value: { ticket: PROJ-123 }               # a static value
```

`command` fixtures may add `json: true` to decode stdout as JSON. A fixture is computed once per
run across all workers, even under `--jobs`; a command that exits non-zero errors the test that
asks for it.
A folder's `crucible.md` is its scope: read before every test file beneath it, outermost first.
`uses()` there with `->in(...)` gives the folders named a test case class, traits, or both;
without `->in()` it gives its own folder. A test file's own `uses()` gives the file, and its class
beats a scope's.

The API: `it`, `test`, `describe`, `beforeEach`, `afterEach`, `beforeAll`, `afterAll`, `uses`,
`pest`, `dataset`, `expect`, `arch`, `alone`; after a test, `->with()`, `->throws()`, `->skip()`,
`->group()`, `->depends()`. `expect()` holds the matchers, each one assertion, and `->not` turns
the next one around, including a matcher added with `expect()->extend()`: its negated form runs the
positive one and passes only when that fails. `->json()` is Pest's: the value is a JSON string, and
what it decodes to is expected next. `expect()->extend(name, fn)` adds a matcher (D-074). `arch()` judges
`toOnlyBeUsedIn`, `toUseStrictTypes` and `toBeFinal` over the declared source; any other arch rule
errors with its name.

A `.php` file that carries `#[Check` or a `@crucible` line is an inline test file too, but that
legacy shape is **off by default**: add a matching `[scan] php` glob (for example
`php = ["app/**/*.php"]`) in `crucible.toml` to discover it. Each documented function or method is
one test (D-073).

A test's id is `<file>::<describe > ... > name>`, where `it('x')` is named `it x`; a multi-file
document adds `#<anchor>` after the file, and a dataset row adds `#<key>`, or `#<index>` when the
dataset has no keys. A test ends as:

| Outcome | When |
|---|---|
| pass | the body returned and asserted at least once |
| fail | a matcher did not hold, or `->throws()` saw nothing thrown |
| error | anything else was thrown |
| skip | `->skip()`, `markTestSkipped()`, or a test with no body |
| risky | the body returned without asserting |

### Order and waiting

A test states what it waits for instead of sleeping a fixed time (D-068).

- A heading that starts with `Step` makes a step of the tests under it, down to the next heading.
  A step's tests run only once every test of the step above passed; otherwise they are skipped,
  naming that step. What one step makes, the next reads through the file's one scope.
- `alone()` makes a file run while no other file runs.
- `expect(fn () => ...)->eventually(seconds)->matcher(...)` asks the matcher again until it holds
  or the time runs out; `eventually(seconds, changes: $path)` sleeps until the path changes, with
  kqueue on macOS and inotify on Linux.

### The PHPUnit names vendor code calls

They are no way to write a test: they exist because Laravel's TestCase extends
`PHPUnit\Framework\TestCase`, and Laravel and the packages a project installs assert through
`PHPUnit\Framework\Assert`: code the project cannot edit. A run that declares `phpunit` gets the
runner's own classes under those names, aliased before the bootstrap (D-065). A name outside the
set is an error, never a pass. Undeclared, no name is aliased, and an error that missed one says
which declaration answers it.

### Selection

`--filter` runs the tests whose id matches: a pattern that parses as a regular expression is one,
anything else is a case-insensitive part of the id, `*` standing for any run of characters. The
tests it leaves out are counted, not reported; a filter that matches nothing fails the run.

`--changed` (against `HEAD`, or `--changed=REF`) asks git what differs, untracked files with it;
`--related FILE`, repeatable, names the changes itself. A test file runs when what it reaches holds
a change: the files its class names lead to through Composer's loaders, and the files a coverage
run saw its tests execute (D-069). A deleted file, `composer.json`, `composer.lock`, `crucible.toml`,
a `crucible.md` scope, the bootstrap or a declared `environment` file runs everything, and the run says
why. A change no graph reaches is named and selects nothing; a change that selects nothing is a run
that exits 0.

`--only php,js` (also `--only php` or `--only js`) filters sides before discovery.
`--tag TAG` and `--exclude-tag TAG` match frontmatter `crucible.tags`; `--ref KEY=VALUE` and
`--exclude-ref KEY=VALUE` match `crucible.refs`; `--group NAME` and `--exclude-group NAME` match
`->group()` or `crucible.group`. Repeated values of one flag are OR, different kinds AND
together, exclusions always win, and the selection applies per test inside the PHP runner.

`--order-by` takes the rules' orders over the files (`default`, `defects`, `duration`, `random`,
`reverse`; `--random-order-seed N` with `random`). `size` is refused: PHP tests declare none.

`--capabilities` prints a versioned JSON document of sides, selection criteria, formats, views,
outcomes and checks for agents and editors, and exits 0.
`cargo-crucible mcp` starts a Model Context Protocol server on stdio (newline-delimited JSON-RPC
2.0) for coding agents. It supports `initialize`, `ping`, `tools/list` and `tools/call` with the
tools `crucible_capabilities`, `crucible_list_tests` (the same selection criteria, returning the
JSON listing), `crucible_run_tests` (the same criteria plus jobs/cache/lock options, returning the
JSON report), `crucible_config` (the normalized configuration JSON), and
`crucible_last_failed` (tests whose last recorded outcome was fail, error or risky). `--root DIR`
selects the project.

Listing options exit 0 and run no checks or tests: `--list-tests`/`--list-test-ids` print one id
per line, `--list-test-files` the files, and `--list-tests-json` one document
`{"version":1,"tests":[...]}` with id, file, name, anchor, dataset, declaration line, groups, tags,
refs and skip reason. Listing happens after `--filter`, `--changed`/`--related`, tags/refs/groups and
sides. A `path:line` positional argument (for example `tests/Cart.crucible.md:42`) runs only the
test declared on the last test line at or above that Markdown line, with every dataset row; a line
above the first test is refused (the file does not run).

### Coverage and types

`--coverage` records the lines each test runs, one Xdebug or pcov window per test. It writes
`coverage-lines.json` and `coverage-map.json` in PHP Crucible's published formats, then reports
each source file under 100% with the lines no test ran, each declared target, and the total,
floored at two places. A target under its floor fails the run; a runner that leaves no coverage
fails it too.

`--observe-types` loads the declared source with probes and fails the run on a phpdoc a call
contradicts, naming the value (D-072).

### Test doubles, assertions, snapshots and static analysis

The PHP runner grows the Pest/PHPUnit surface the other Crucible carries:

- **Test doubles**: `$this->createMock()`, `createStub()`, `createPartialMock()`,
  `createConfiguredMock()`, `getMockBuilder()->onlyMethods(...)->getMock()`,
  `expects($this->once())->method(...)->with(...)->willReturn(...)`, argument matching and
  automatic verification after `tearDown()`. Final, readonly classes and enums are refused by name.
  A run that declares `declare = ["mockery"]` also aliases `Mockery` and `Mockery\MockInterface` to
  a small facade over the same doubles: `Mockery::mock(Foo::class)->shouldReceive('bar')->once()->
  with(1)->andReturn(2)`, verified at test end by `Mockery::close()`; `Mockery::spy()` and the
  common `zeroOrMoreTimes`/`andReturns` spellings are included.
- **Assertions and matchers**: the common PHPUnit `assert*` surface (types, strings, arrays,
  files and directories, JSON, XML, snapshots, shapes) and Pest-style expectation matchers,
  including Kaly-style `notTo*` aliases, `value()`, and an external `check()` helper.
- **Property tests**: `Gen::int()`, `Gen::string()`, `Gen::bool()`, `Gen::float()`,
  `Gen::array()`, `Gen::oneOf()` and `Gen::of('<PHPStan type>')` feed `property(name, ...$gens,
  $fn)` (25 draws by default); `table($subject, $rows)` registers one test per row.
- **Architecture rules**: `toUse`, `toOnlyUse`, `toUseNothing`, `toOnlyBeUsedIn`,
  `toBeUsedInNothing`, `toUseStrictTypes`, `toBeFinal`, `toBeReadonly`, `toBeAbstract`,
  `toBeInterfaces`, `toBeClasses`, `toBeTraits`, `toBeEnums`, `toBeIntBackedEnums`,
  `toBeStringBackedEnums`, `toExtend`, `toImplement`, `toExtendNothing`, `toImplementNothing`,
  `toUseTrait`, `toHaveSuffix`, `toHaveMethodsDocumented`, `toHavePropertiesDocumented`, with
  `ignoring()`.
- **Snapshots**: `expect($value)->toMatchSnapshot()`, `toMatchInlineSnapshot()`,
  `$this->assertMatchesSnapshot()` and `assertMatchesInlineSnapshot()` share the
  `__snapshots__/<file>.snap` store shape with the JavaScript side; `--update-snapshots` records
  or replaces values.
- **PHPStan**: the runner embeds an extension for `expect()` generics and narrowing
  (`toBeString()` narrows the subject, `$this->assertIs*` narrows like `if`), `toMatchShape()`
  and assertion conditions. The declared `phpstan` check includes it automatically; `--phpstan-init`
  writes `phpstan-crucible.neon` and copies the runner into `.crucible.cache/phpstan-runner/`
  (run PHPStan with `--autoload-file=.crucible.cache/phpstan-runner/phpstan/autoload.php`).
  Adapted from `cruciblephp/phpstan-crucible`, the same extension also reports: a
  `#[\SensitiveParameter]` value reaching a PSR-3 logger message/context
  (`sensitiveParameter.logged`); a method no test covers from `.crucible.cache/coverage-lines.json`
  or Clover (`coverage.untestedMethod`); an untyped `array`/`iterable` slot with the types the tests
  were observed passing or returning from `observed-types.json` (`observedType.iterableValue`);
  and unusable/stale coverage or observed-type data (`crucible.dataMissing`,
  `crucible.dataUnreadable`, `crucible.coverageStale`). Parameters `crucibleCoverage.path` and
  `crucibleObservedTypes.path` default to `auto` (`.crucible.cache` when present; `null` turns a
  source off).
- **PHPStan type tests in Markdown**: a `*.crucible.md` under the run's test paths holding a
  `types` fence is a type-test document, self-selected with no config key (D-099; the old
  `typeTests` key is refused). Its PHPStan configuration is the configuration of a declared PHPStan
  check (`[checks.<name>] phpstan = "phpstan.neon"`) when there is one, else `phpstan.neon`; other
  fences, including `php`, are untouched. Its `types` fences compile to line-preserving PHP in the
  cache and PHPStan analyses them.
  Every `assertType()`, `assertNativeType()`, `assertSuperType()` and
  `assertVariableCertainty()` call inside a `types` fence is one test, passing when PHPStan reports
  no error on that Markdown line; every line carrying `// crucible-type-error <identifier>` is one
  test, passing only when PHPStan reports that identifier there. Other PHPStan errors are errored
  entries, a document with no assertion tests nothing, and missing PHPStan is an error. One
  analysis runs after the tests and folds into the same events, report, counts and exit code as a
  `types` suite.

  ````md
  # Types

  ```types
  assertType('int', 1);
  $sum = ids()[0] + 'x'; // crucible-type-error binaryOp.invalid
  ```
  ````
- **Coverage outputs**: `--min PERCENT` judges the total line coverage; `--coverage-clover`,
  `--coverage-openclover`, `--coverage-cobertura` and `--coverage-crap4j` write their XML from
  the same merged coverage lines/map.
- **Browser helpers**: `Page` includes `waitForNetworkIdle()`, `waitForScript()`,
  `waitForLoadState()`, `waitForReady()`, `press()`, `pause()`/`waitForTimeout()`,
  `assertInertiaComponent()`, `assertInertiaProp()`, `wireClick()` and `assertWireSet()` beside its
  DOM interactions, plus the
  accessibility helpers (`auditAccessibility()`, `assertAccessible()`, `accessibilityTree()`,
  `ariaSnapshot()`, `accessibleName()`, `assertAccessibleName()`, `assertReflows()`,
  `assertNoHorizontalOverflow()`, `emulateMedia()`, `focusTrail()` and `assertFocusVisible()`)
  described under Experimental native browser.

### Checks, browser and JavaScript

The checks a run declares (`command`, `phpstan`, `phpcpd`) run at once before its tests, and one
that does not pass fails the run (D-071). Browser tests drive Chromium through the project's own
Playwright, the pages answered in the test's own process (D-067).

A declared `js` runs the JavaScript side on Crucible's own runner (D-081; D-097 removed the old
`vitest` tier). The JavaScript tests are the `js` and `ts` fences of `*.crucible.md` documents
(line-preserving; `ts` types stripped), which run as one module per document, skipping hidden
folders, `node_modules` and `vendor`. Standalone scripts are discovered only when a `[scan] js`
glob matches them; `[js] include`/`exclude` then filter every JavaScript test file (including
Markdown documents) and `exclude` wins, so custom standalone filenames need a matching
`[scan] js` pattern. Its test files read the merged namespaced frontmatter context (`crucible:` +
`meta:`) from the root, ancestor `crucible.md` scopes and the document: `import { meta } from
'vitest'` (or `'crucible'`) with `meta('vars.key')`/`meta()`, and every test and hook body
receives the context object as its first argument (`it('reads', ({ source }) => ...)`). Files run
on warm `node` workers (Node 22.15 or newer; older refuses by name), one module graph per file, up
to `--jobs` adaptive workers with a V8 compile cache under the run's cache directory. The runner
answers `import ... from 'vitest'` with its own API — `describe`, `it`/`test`, hooks, `it.each`,
`expect` and its matchers, plus module mocking (`vi.mock`, `vi.hoisted`, `vi.doMock`, `vi.unmock`,
`vi.importActual`, `vi.importMock`) — so no Vitest is installed; TypeScript runs through Node's
type stripping and the project's Vite, when present, loads Vue single-file components, aliases
and plugins. The `[js]` table of `crucible.toml` supplies the runner and test options; the Rust
CLI validates the whole file against the config schema and the JavaScript worker reads the same
table directly (D-100):

| `[js]` key | Default | What |
|---|---|---|
| `runner` | `"built-in"` | Crucible's own runner, or the name of an entry under `[js.runners.<name>]` |
| `runners.<name>` | — | `script` (a worker speaking `crates/js/PROTOCOL.md`) and optional `node`; named workers are selected by `[js] runner` or per-document `crucible.js_runner` |
| `node` | `"node"` | the node binary for the side and its workers |
| `setupFiles` | `[]` | JS files loaded before each test file |
| `globals` | `false` | expose `describe`, `it`/`test`, `expect`, `vi` and the hooks as globals |
| `testTimeout` | `5000` | milliseconds before a test times out |
| `hookTimeout` | `5000` | milliseconds before a hook times out |
| `environment` | `"node"` | `"node"` or `"jsdom"` (the project's own `jsdom`) |
| `include` / `exclude` | built-in discovery / `[]` | globs over all JavaScript test files, including `*.crucible.md`; `exclude` wins. Built-in discovery is Markdown cells plus files matching `[scan] js`; custom standalone names need a `[scan] js` pattern too |
| `alias` / `define` | `{}` | string maps applied to the test modules (Vite-style replacement expressions for `define`) |
| `clearMocks` / `resetMocks` / `restoreMocks` / `unstubGlobals` | `false` | run the corresponding `vi.*` reset before each test |

`cargo-crucible config` prints this normalized document as JSON (schema 2, `scan`, `js` options
with defaults, `js.runner`/`js.runners` and the fingerprint) without starting tests; `--root DIR`
and `--config FILE` select the project config. `--update-snapshots` also rewrites existing
JavaScript file snapshots. Outcomes are the rules' (`pass`, `fail` for `AssertionError`, `error`
otherwise, `skip`, `incomplete` for a todo, `risky` when no expectation ran, and a file that does
not load or whose `afterAll` throws is broken). `--filter` reaches the workers,
`--changed`/`--related` select by the JavaScript side's decision and an Oxc import graph, and
`--coverage` takes V8 precise coverage per test into the same lines/map artifacts PHP writes.
`[js] runner = "vc-test"` selects `[js.runners.vc-test]`, whose `script` speaks
`crates/js/PROTOCOL.md` (`--crucible-worker <rules.json> <root> <filter>`); vapor-chamber's
vc-test is one, so its Vue and TypeScript suite runs under Crucible. A document or ancestor scope
can override the project runner with frontmatter `crucible.js_runner` (`"built-in"` or a named
runner); the choice applies to the whole document and standalone files use the project default.
An unknown runner name refuses the run by file name.

## 10. Shared by every side

What is not a language's is one lib (D-062, D-075, D-081, D-082), so it means the same on any
side:

- **Outcomes and exit codes.** pass, fail, error, skip, incomplete, risky; exit 0 for success, 1
  for failures or anything a fail-on switch promoted, 2 when the run could not proceed.
- **History and orders.** The outcomes of the last 8 runs per test, each older one worth half;
  the `defects` order ranks by that score. The Rust side keeps `<cacheDirectory>/history.json`, the
  PHP side `.crucible.cache/results.json`.
- **The event stream.** One JSON object per line, version 1, each starting with `ver`, `event`,
  `ts`, `seq`. The events: `run:start`, `run:interrupt`, `run:finish`, `suite:alone`,
  `suite:start`, `suite:finish`, `test:start`, `test:finish`, `test:output`, `test:watch`,
  `test:wait`, `check:finish`, `step:finish`, and the browser tier's `browser:ask` and
  `browser:response`.
- **Markdown test files.** A `*.crucible.md` file is a test file on both sides: in a Rust
  package its Rust blocks run through rustdoc (section 6), in a PHP project its `php` fences run in
  the runner (section 9).
- **The reports.** `--format` and `--report FORMAT=PATH` with `human`, `agent`, `json`,
  `markdown`, `junit`, `sarif`, `ndjson` and `pdf` (section 6); each check is a step, and the
  tests are one. When stdout carries a report, the run's own text goes to stderr.
- **The readers.** `--teamcity`, `--testdox`, `--testdox-text`, `--testdox-html`,
  `--testdox-summary` and `--log-otr`, fed each test as it finishes.
- **The plugins.** Report formats, subscribers (`--subscriber NAME`) and progress views
  (`--view NAME`) are processes. Every side reads them from `crucible.toml`'s `[plugins]` (the
  Rust side falls back to Cargo metadata when no file exists). The built-in live views (`auto`, `map`, `map-fullscreen`,
  `plain`, `console`, `console-fullscreen`) are the shared terminal UI's, not plugins.
- **Selection and coverage.** `--related` uses the JavaScript side's decision and Oxc import
  graph whether the JavaScript side runs on Crucible's runner or a named worker; `--coverage`
  turns both runners' V8 data into the same `coverage-lines.json`/`coverage-map.json` artifacts
  as PHP. vapor-chamber's vc-test conformance job exercises both with the real binary.
- **The terminal UI.** `crucible-ui` draws the live map and the report left after it for every
  side (D-082).

## 11. Design record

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
- **D-062** — one tool for PHP and Rust, six crates over one lib.
- **D-063** — one command, `cargo-crucible`; the project names the side.
- **D-064** — the PHP side runs its own runner, and a test speaks Crucible.
- **D-065** — the PHPUnit names exist only when the run declares them.
- **D-066** — the root `crucible.md` declares the run (superseded by D-095: `crucible.toml` is the one project configuration).
- **D-067** — the browser tier drives the project's own Playwright.
- **D-068** — a test states what it waits for.
- **D-069** — selection, coverage and the cache are PHP's D-036 and D-041, in the published formats.
- **D-070** — the JavaScript tier is the project's Vitest, folded into the run (superseded by D-097).
- **D-071** — the checks a run declares run before its tests.
- **D-072** — `--observe-types` holds the phpdocs to what the tests passed.
- **D-073** — the inline dialect.
- **D-074** — a project's own matchers.
- **D-075** — what both sides share, and how each speaks it.
- **D-076** — an Xdebug loaded in another mode is switched to coverage.
- **D-077** — the PHP side runs on PHP 8.4, 8.5 and 8.6; an older PHP is refused by name.
- **D-078** — 1.0.0 on every crate.
- **D-079** — the documents are held to the code.
- **D-080** — project configuration in `crucible.toml`, configurable cache paths, `--config` and `--no-config`.
- **D-081** — the JavaScript side is Crucible's runner, or one that speaks its protocol.
- **D-082** — one terminal UI for every side.
- **D-095** — one project configuration for every side: `crucible.toml`.
- **D-096** — legacy inline PHP and standalone JS discovery opt in through `[scan]` (originally `[compat]`, replaced by D-101).
- **D-097** — the built-in JavaScript runner replaces the Vitest tier, with module mocking and test configuration.
- **D-098** — one shared `crucible.toml` parser serves a fingerprinted run configuration snapshot to the workers.
- **D-099** — self-selected `types` fences, root `crucible.md` legacy-key warning, custom JS `include`, JS snapshot update.
- **D-100** — JS workers read `[js]` directly from `crucible.toml`; include/exclude cover Markdown; JS snapshots use Vitest format.
- **D-101** — namespaced side-owned TOML (`[php]`, `[js]`, `[rust]`), `[scan]` discovery, named JS runners and per-document `crucible.js_runner`, namespaced frontmatter (`crucible:`, `meta:`), JSON Schema validation served by CLI/MCP and published with the site; see BREAKING-CHANGES.md.
- **D-102** — native CDP accessibility reads Chrome's accessibility tree for roles, names, snapshots, audits, reflow, media emulation and focus traversal.

## 12. Current limits and next decisions

Not yet:

- the Laravel for Rust adapter;
- test-level impact selection on the Rust side (a change selects packages; the selectors of
  section 4 select tests); the PHP side selects test files by its class graph (section 9);
- PHP's bundled PHPStan extension covers the assertion and expectation narrowing surface; the
  dataset/table closure typing and Pest `$this` hook-property extensions of PHP Crucible are not
  ported yet, and `mutate` is a small comparison-operator mutation proof over covered lines.
- the Rust side exposes root frontmatter as environment variables (`CRUCIBLE_META_<KEY>`) and `CRUCIBLE_META_FILE` (JSON under the cache directory), not per-Markdown-file context yet;
- the built-in JavaScript runner's Vitest API is `describe`, `test`/`it`, hooks,
  `only`/`skip`/`todo`/`skipIf`/`runIf`, `it.each`, `expect`'s matchers, `vi.fn`/`vi.spyOn`,
  fake timers (`vi.useFakeTimers` with advance/run and `vi.setSystemTime`), `expect.extend`,
  `expect.poll`, module mocking (`vi.mock`, `vi.hoisted`, `vi.doMock`, `vi.unmock`,
  `vi.importActual`, `vi.importMock`), and file/inline snapshots (`toMatchSnapshot`,
  `toMatchInlineSnapshot`); JavaScript snapshots use Vitest's `.snap` format (old Crucible snapshots
  remain readable; unknown formats are refused until `--update-snapshots`), and
  `--update-snapshots` rewrites both file and inline snapshots. Exotic values outside the common
  Vitest serializer subset may format differently. A project needing
  another runner may name a worker such as vc-test (D-081);
- a custom harness or a `#[crucible::test]` dialect.

Those are decisions, not accidental omissions. The package-level selection is honest until a
dep-info or test-level measurement says otherwise.

## 13. Development

```bash
npm ci --prefix crates/js/tests/fixture-vue
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

The PHP side's tests run its fixture suite with the `php` on `PATH`; put a PHP 8.4, 8.5 or 8.6
first on `PATH` to test that version.

The workspace:

```text
crates/rules   crucible-rules   the rules, from rules.json, built in
crates/events  crucible-events  the live event stream
crates/report  crucible-report  the run report, its formats, readers and plugins
crates/php     crucible-php     the PHP side: its runner, built in
crates/rust    crucible-rust    the Rust side: cargo, nextest, llvm-cov, mutants, syn, Laravel
crates/cli     cargo-crucible   the command, and the PHP side's run around the runner
golden/rust                     the Rust side's 42 golden runs
```

The tests cover the report formats and exit codes, the changed-file to package mapping, the
workspace-file case, `--list` parsing, the cargo subcommand argument handling, which side a
command line picks, and the PHP runner on its fixture suite. The golden runs hold the Rust side's
output byte for byte:

```bash
cargo build --workspace
GOLDEN=$(mktemp -d)
golden/rust/run.sh "$PWD/target/debug/cargo-crucible" crucible "$GOLDEN/out" "$GOLDEN/work"
diff -r golden/rust/expected "$GOLDEN/out"
```

The tests that need a real oracle (the browser through Playwright, the PHPUnit names under the
real Laravel) are ignored by name unless `CRUCIBLE_ORACLE` names a project that has them;
`cargo test -- --include-ignored` runs them.

## 14. License

MIT. The Crucible name and logo are trademarks of Luciano Federico Pereira and are not covered
by the licence.
