# Crucible — command-line options

One program, `cargo-crucible`, for PHP and Rust. `cargo crucible` is always the Rust side: Cargo
calls the installed `cargo-crucible` binary and strips the subcommand name. The bare
`cargo-crucible` reads its project: a root with `crucible.md` or `composer.json` is the PHP side,
a root with only `Cargo.toml` the Rust side, a root with neither the PHP side. `--root DIR` names
the root, else it is the working directory. "Options" below are the Rust side's; "PHP options"
are the PHP side's.

## Usage

```text
cargo crucible [OPTIONS] [FILTER]
```

`FILTER` is an optional test-name filter, passed to `cargo test`.

## Options

| Option | Meaning |
|---|---|
| `--format <human\|agent\|json\|markdown\|junit\|sarif\|ndjson\|pdf>` | Output format. Default: `human`. |
| `--view <auto\|plain\|console\|map\|console-fullscreen\|map-fullscreen\|plugin>` | Live progress view. `auto` and `map` draw the inline map on a terminal that redraws: one cell per test, the running test, elapsed and remaining time, a progress bar, then the passed tree and the verdict; `map-fullscreen` draws it on the alternate screen; `plain`, `console` and `console-fullscreen` keep the report alone; any other name runs a declared progress-view plugin (D-050, D-082). |
| `--report <format=path>` | Write an extra report to a file; `--format` still goes to the console. Repeatable. The format may be a report-format plugin's name (D-050). |
| `--subscriber <name>` | Feed the live event stream to a subscriber plugin. Repeatable. |
| `--executor <auto\|cargo\|nextest>` | Test executor. `auto` uses nextest when it is installed, cargo otherwise. Default: `auto`. |
| `--teamcity` | Replace the progress output with TeamCity service messages: a `flowId` on each, a suite per file, `locationHint` to each test's file and line. |
| `--testdox` | Replace the progress output with the testdox documentation: each file's tests as sentences, `[x]` for a pass. |
| `--testdox-text <file>` | Write the testdox documentation as text. |
| `--testdox-html <file>` | Write the testdox documentation as an HTML page, with an OK, FLAKY or FAILED badge. |
| `--testdox-summary <file>` | Write the testdox tally alone. |
| `--log-otr <file>` | Write an Open Test Reporting event log in the core schema. |
| `--log-events-json <file>` | Write the live event stream as NDJSON. |
| `--log-events-text <file>` | Write the live event stream as `seq event` lines. |
| `--log-events-verbose <file>` | Write the live event stream with each payload field. |
| `--reproducible` | Leave out what the run's timing decides in what is written for machines, and stamp times with `SOURCE_DATE_EPOCH`. |
| `--retries <N>` | Retry failing tests N times. Needs `cargo nextest`, or Crucible's executor (`--order-by`, `--repeat`). |
| `--shard <M/N>` | Run the Mth of N hash-stable shards. Needs `cargo nextest`. |
| `--test-threads <N>` | Number of test threads. Serial tests: `--test-threads 1`. |
| `--stop-on-failure` | Stop the test run at the first failure, at the runner's granularity. |
| `--fail-on-all-issues` | Turn on every fail-on option. |
| `--fail-on-flaky` | Fail the run when a test passed only on retry. Needs `--retries`. |
| `--fail-on-skipped` | Fail the run when a selected test is ignored. |
| `--fail-on-empty-test-suite` | Fail the run when it ran no test; the default. |
| `--no-fail-on-empty-test-suite`, `--do-not-fail-on-empty-test-suite` | Pass a run that ran no test. |
| `--exclude-filter <name>` | Leave out tests whose name contains `<name>`; repeatable. Passed as `--skip`. |
| `--jobs <N>` | Number of build jobs. |
| `--doctor` | Check cargo, git, metadata, nextest, cpd, fmt and clippy instead of running tests. |
| `--completion <bash\|zsh\|fish>` | Print the shell completion script and exit. |
| `--init` | Write a starter `crucible.toml` into the project root; exit 1 when it is there. |
| `--config <file>` | Read configuration from `<file>` instead of the project's `crucible.toml`. |
| `--no-config` | Ignore `crucible.toml`, `tests/crucible.toml` and Cargo metadata configuration; use the built-in defaults. |
| `--manual`, `manual` | Print this manual. |
| `extensions [--key <name>] [--format human\|json]` | List every report format, subscriber, progress view, check and runner, and whether its program is found. |
| `--watch` | Re-run when source files change. Ctrl-C stops it. |
| `--no-tests` | Run only the checks; skip the test suite and doctests. Needs `--check` or a configured check. |
| `--changed[=<ref>]` | Select the packages touched since `HEAD`, or since `<ref>`. Runs the whole workspace when the change is outside them. `--dirty` is the working-tree spelling. |
| `--related <file,...>` | Select the packages containing these files. A file outside every package runs the whole workspace. |
| `--last-failed` | Select the packages recorded by the last non-zero run; with no record, run the whole workspace. |
| `--min <percent>` | Fail the coverage step below this line coverage, as printed; runs the coverage check. |
| `--coverage-branch` | Also collect branch coverage, on a nightly toolchain; runs the coverage check. |
| `--coverage-condition` | Also collect condition coverage, on a nightly toolchain; runs the coverage check. |
| `--path-coverage` | Also collect path coverage, from an instrumented copy of the workspace; runs the coverage check. |
| `--coverage-cobertura <file>` | Write llvm-cov's Cobertura XML to `<file>`; runs the coverage check. |
| `--coverage-html <dir>` | Write llvm-cov's HTML report into `<dir>`; runs the coverage check. |
| `--coverage-text <file>` | Write llvm-cov's line-by-line text report to `<file>`; runs the coverage check. |
| `--coverage-lcov <file>` | Write llvm-cov's LCOV to `<file>`, the format most CI coverage services read; runs the coverage check. |
| `--coverage-clover <file>` | Write a Clover XML report to `<file>`, built from llvm-cov's lines; runs the coverage check. |
| `--coverage-openclover <file>` | Write an OpenClover XML report to `<file>`, built from llvm-cov's lines; runs the coverage check. |
| `--coverage-crap4j <file>` | Write a Crap4J XML report (complexity against coverage) to `<file>`; runs the coverage check. |
| `--coverage-xml <dir>` | Write PHPUnit's coverage XML into `<dir>`; runs the coverage check. |
| `--check <checks>` | Checks to run after the tests, comma-separated. With no value, `laravel` runs when the project depends on `laravel-rust` and has `src/app.rs`; otherwise no check runs. Supported: `laravel`, `cpd`, `fmt`, `clippy`, `coverage`, `mutants`, `typecheck`. |
| `--list` | List tests through `cargo test -- --list` instead of running them. Supports `human`, `agent` and `json`. |
| `--list-tests-json` | List the selected tests as one JSON document, `{"version":1,"tests":[{"id","file","name","line"}]}`. |
| `--profile` | List the ten slowest tests in a `profile` step, each with its time and its share of all the tests' time. Uses nextest's times, or runs through Crucible's executor when the run would use cargo. |
| `--order-by <order>` | `default`, `reverse`, `random`, `defects`, `duration` or `size`. Any but `default` runs each test alone through Crucible's executor. |
| `--random-order-seed <N>` | The seed for `--order-by random`, so an order can be replayed. A random run prints its seed in the executor line. |
| `--repeat <N>` | Run every selected test N times, pass or fail, through Crucible's executor. |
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
| `--assignee <name>` | Narrow `--todos` to one assignee. |
| `--issue <id>` | Narrow `--todos` to one issue. |
| `--rules` | List the Laravel rules and what each reports. Reads no project. Supports `human`, `agent` and `json`. |
| `--explain <rule>` | Print what one Laravel rule reports. An unknown rule is an error. |
| `-h`, `--help` | Print this help. |
| `-V`, `--version` | Print the version. |

## PHP options

```text
cargo-crucible [OPTIONS] [PATH ...]
```

Each `PATH` is a test file or a folder under the root, `tests` by default. The rules, exit
codes, report formats, readers and plugins are the Rust side's (see "Formats", "Event stream"
and "Exit codes").

Repeat, retry, stop-on-failure and test sharding require the built-in JavaScript runner.

| Option | Meaning |
|---|---|
| `--root DIR` | The project's root, which holds `crucible.md` or `composer.json`; the working directory by default |
| `--config FILE` | Read configuration from `FILE` instead of `<root>/crucible.toml` (or `<root>/tests/crucible.toml`) |
| `--no-config` | Ignore `crucible.toml` configuration and use defaults (cache `.crucible.cache`, tests under `tests`) |
| `--php BIN` | The `php` each test file runs in; `php` by default |
| `--jobs N` | Test files at once; the machine's cores by default |
| `--events FILE` | Write the run's event stream to `FILE` |
| `--filter PATTERN` | Run the tests whose id matches: a regular expression, else a case-insensitive part of the id, `*` any run of characters |
| `--exclude-filter PATTERN` | Leave out tests whose id matches `PATTERN`; repeatable |
| `--shard M/N` | Run only the Mth of N hash-stable slices of the test ids |
| `--dirty` | Alias for `--changed` over the working tree and untracked files |
| `--parallel N` | Alias for `--jobs N` |
| `--update-snapshots` | Record or replace snapshots instead of failing a mismatch |
| `--phpstan-init` | Write `phpstan-crucible.neon` and the bundled PHPStan extension into `.crucible.cache` and exit |
| `--watch` | Re-run when the project changes; Ctrl-C stops it |
| `--last-failed` | Run tests whose most recent recorded outcome was `fail`, `error` or `risky`; without recorded failures, run the suite |
| `--fail-on-skipped` | Fail the run when any selected test is skipped |
| `--fail-on-flaky` | Fail the run when a test passes after a retry |
| `--fail-on-all-issues` | Fail the run on skipped or flaky tests |
| `--no-fail-on-empty-test-suite` | Allow a selection that runs no tests to pass |
| `--profile` | Print the ten slowest tests after the run |
| `--repeat N` | Run every selected test N times; must be above zero |
| `--retries N` | Retry failed tests up to N times before recording the outcome |
| `--stop-on-failure` | Stop running subsequent tests in a file after a failure |
| `--run-test-id ID` | Run only the test with this id; repeatable |
| `--test-id-filter-file FILE` | Run the ids listed in `FILE`, one per line, `#` comments allowed |
| `--test-files-file FILE` | Run only the test files listed in `FILE`, one per line |
| `--changed[=REF]` | Run the test files that reach what differs from `REF` (`HEAD` by default), the working tree and untracked files with it |
| `--related FILE` | Run the test files that reach `FILE`; repeatable |
| `--coverage` | Record the lines each test runs with Xdebug or pcov, write the published coverage formats and judge the declared targets |
| `--min PERCENT` | Fail the coverage step below this line-coverage percentage; implies `--coverage` |
| `--coverage-clover FILE` | Write Clover XML; implies `--coverage` |
| `--coverage-openclover FILE` | Write OpenClover XML; implies `--coverage` |
| `--coverage-cobertura FILE` | Write Cobertura XML; implies `--coverage` |
| `--coverage-crap4j FILE` | Write Crap4J XML; implies `--coverage` |
| `--observe-types` | Hold the declared source's phpdocs to what the tests passed and got back |
| `--teamcity` | Write TeamCity service messages on stdout |
| `--testdox` | Write the testdox documentation on stdout |
| `--testdox-text FILE` | Write the testdox documentation as text to `FILE` |
| `--testdox-html FILE` | Write the testdox documentation as HTML to `FILE` |
| `--testdox-summary FILE` | Write the testdox tally alone to `FILE` |
| `--log-otr FILE` | Write the Open Test Reporting log to `FILE` |
| `--format FORMAT` | Print the run report on stdout as `human`, `agent`, `json`, `markdown`, `junit`, `sarif`, `ndjson` or `pdf`; the run's own text goes to stderr |
| `--report FORMAT=PATH` | Also write the run report to `PATH`, in a format or a declared report-format plugin; repeatable |
| `--order-by ORDER` | Run the files in `default`, `defects`, `duration`, `random` or `reverse` order |
| `--random-order-seed N` | Seed `--order-by random`; the clock by default, and said |
| `--subscriber NAME` | Feed a declared subscriber plugin the event stream; repeatable |
| `--only SIDES` | Run only these sides, comma-separated: `php`, `js` |
| `--tag TAG` | Run tests whose document/cell frontmatter tags include `TAG`; repeatable (any) |
| `--exclude-tag TAG` | Never run tests with `TAG`; repeatable |
| `--ref KEY=VALUE` | Run tests whose frontmatter refs contain `KEY: VALUE`; repeatable (any) |
| `--exclude-ref KEY=VALUE` | Never run tests with that ref; repeatable |
| `--group NAME` | Run tests in `NAME` (from `->group()` or frontmatter `group`); repeatable (any) |
| `--exclude-group NAME` | Never run tests in `NAME`; repeatable |
| `--list-tests` | List the selected tests, one id per line, and exit 0 |
| `--list-test-ids` | List the selected test ids, one per line, and exit 0 |
| `--list-test-files` | List the test files holding selected tests, one per line |
| `--list-tests-json` | List the selected tests as one JSON document (id, file, name, anchor, dataset, line, groups, tags, refs, skipped) |
| `--capabilities` | Print the machine-readable capability document (JSON) and exit |
| `--no-gate` | Run the tests even when a gating check (PHPStan by default) fails |
| `--no-cache` | Neither read nor write the per-file result cache |
| `--explain-cache` | Say on stderr why each file's result was stored, reused or left out, and why the cache is off for the run (for example `--coverage` or `--retries`) |
| `--lock-timeout SECONDS` | Wait this long for another run's file lock before failing (default 300) |
| `--view NAME` | The live view: `auto` and `map` (the default on a terminal that redraws) draw the run as a map inline, one cell per test, with the running test, elapsed and remaining time and a progress bar, then leave the passed tree and the verdict; `map-fullscreen` draws it on the alternate screen; `plain`, `console` and `console-fullscreen` keep the report alone; any other name runs that declared progress-view plugin |
| `--help` | Print the usage |

Subcommands of the PHP-side binary: `config` (print the normalized configuration JSON),
`schema config|frontmatter` (print the JSON Schemas that bind `crucible.toml` and Markdown
frontmatter), `migrate-config` (write the current `crucible.toml` shape from `phpunit.xml`),
`extensions`, and `mcp` (Model Context Protocol over stdio). The same schemas are published
at `https://cruciblerust.github.io/crucible/schema/` and served by MCP `crucible_schema`; see
BREAKING-CHANGES.md for the namespaced config/frontmatter shape.

## Formats

| Format | Shape |
|---|---|
| `human` | A heading, the selection, each step and one result line |
| `agent` | One line per step and a summary, with escaped detail |
| `json` | The same report as a JSON document |
| `markdown` | A Markdown document with a step table and the failure detail |
| `junit` | JUnit XML, one test case per step |
| `sarif` | SARIF 2.1.0, one result per failed or errored step |
| `ndjson` | One versioned event per line: run, step, summary |
| `pdf` | A plain, deterministic PDF report using the built-in Courier font |

Findings are structured data: `rule`, `file`, `line`, `message`, `severity`. The `agent` format
adds one `FINDING` line per finding; JSON carries the array; SARIF maps each finding to a physical
location; JUnit includes it in the failure text; PDF prints it.

All formats carry the same facts and the same exit code. A single format can be redirected:

```bash
cargo crucible --format markdown > report.md
cargo crucible --format junit > junit.xml
cargo crucible --format sarif > report.sarif
cargo crucible --format ndjson > events.ndjson
cargo crucible --format pdf > report.pdf
```

To keep the console stream and also write machine reports, use `--report` once per file. The
parent directory is created:

```bash
cargo crucible --format agent --report junit=target/crucible-junit.xml \
  --report sarif=target/crucible.sarif
```

`--report` conflicts with `--list`; a listing is not a report.

### Report, subscriber and progress-view plugins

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

`--list` supports only `human`, `agent` and `json`; a listing is not a run.

## Event stream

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

## Reproducible output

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

## Markdown test files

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

## Runners for other languages

A block in another language runs through a runner configured for its tag (D-044), in
`crucible.toml`'s `[rust.runners.<name>]`; the Rust side falls back to Cargo metadata
(`[package.metadata.crucible.runners.<name>]` or the workspace's table) when no file exists. A runner that reads
standard input gets a document's blocks of its tag piped in, every other line blank, so a
failure's line is the Markdown's. A runner that cannot, Vitest among them, is a report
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

## Shell completion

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

## Live view

`--view auto` and `--view map` (the default on an interactive terminal) draw the shared map
inline: one cell per test (pending, passed, failed, skipped), the current test, elapsed and
remaining time, the wall clock and a progress bar, then leave the passed tree, the problems and
the verdict on screen (D-082). The map describes a test run; a checks-only run (`--no-tests`)
reads better in `--view console`, and `plain`, `console` and `console-fullscreen` keep the
plain report alone. `console-fullscreen` and `map-fullscreen` draw on the alternate screen and
restore the scrollback on exit. Any other `--view` runs that declared progress-view plugin. The
live view is POSIX-first, written in Crucible itself, and adds no dependency. It never runs under
CI, in a pipe or with `TERM=dumb`; those keep the plain report. Any explicit `--view` needs
`--format human`.

With `--watch`, the live view stays open across runs. `q` quits and prints the last report,
`r` reruns now, `a` runs the whole workspace and `f` runs the last-failed selection. Fullscreen
uses the alternate screen on POSIX and the native Windows console; other platforms use the inline
view.

The inline frame redraws the same rows and leaves the final report below; the fullscreen variants
own the alternate screen and restore the scrollback on exit. The view is not used with `--doctor`
or `--list`. `--report` files are written after the view finishes, so a machine format and the live
view never touch each other.

## Exit codes

| Code | Meaning |
|---|---|
| `0` | Every step passed. |
| `1` | A step failed. |
| `2` | The run could not proceed — metadata, git, an invocation error, or a tool a step needs is not installed. |

The PHP side exits the same way: `1` when a test or a declared check did not pass, `2` when the
run could not proceed (an unknown option or declaration, a bootstrap that is not there).

A step says which of three things happened: `failed` when its tool ran and found something,
`error` when Crucible or the tool broke while running, and `missing` when the tool is not
installed (D-037). A missing step names the tool and its install command, as
`` `cargo llvm-cov` is not installed; install it with `cargo install cargo-llvm-cov` ``. It is
recognised from cargo's or rustup's own error when the check fails, so a run with every tool
installed pays nothing for it; Crucible never installs anything itself. The summary counts it apart,
`missing=N`, with the status `missing` when nothing errored. `--executor nextest` without
nextest is a missing step too, and the checks still run.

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

## Examples

```bash
# Whole workspace
cargo crucible

# Only the packages touched by the working tree
cargo crucible --changed
# The same, spelled explicitly
cargo crucible --dirty

# Only the packages touched since main, committed or not
cargo crucible --changed=main

# Only the packages containing these files
cargo crucible --related src/lib.rs,crates/cart/src/lib.rs

# Only the packages that failed last time
cargo crucible --last-failed

# The agent view, with nextest and the checks folded in
cargo crucible --changed --format agent --executor nextest --retries 2 --check cpd,fmt,clippy

# The opt-in coverage and mutation integrations
cargo crucible --check coverage
cargo crucible --check mutants

# The first framework-aware pass
cargo crucible --check laravel

# Keep the agent stream and write JUnit for CI
cargo crucible --format agent --report junit=target/crucible-junit.xml

# Only the framework pass, without the test suite
cargo crucible --no-tests --check laravel

# One hash-stable shard of the selected packages
cargo crucible --changed --executor nextest --shard 1/4

# Check the toolchain and project before a run
cargo crucible --doctor
cargo crucible --doctor --format json

# Re-run the affected packages while editing
cargo crucible --watch --changed --format agent

# One test name, in the human view
cargo crucible cart::adds

# List tests
cargo crucible --list
cargo crucible --list --format json
```

## Execution

`--executor auto` (the default) runs `cargo nextest run` when `cargo nextest` is installed and
falls back to `cargo test` otherwise. `--executor cargo` and `--executor nextest` choose one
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
shards.

`--test-threads N` runs the test harness with N threads: cargo gets `-- --test-threads=N`,
nextest gets `--test-threads N`. `--jobs N` bounds the build: cargo gets `--jobs N`, nextest gets
`--build-jobs N`. The doctest step follows both. They conflict with `--list`, `--doctor` and
`--no-tests`.

`--exclude-filter NAME` leaves out the tests whose name contains `NAME`; repeat it for more. Every
runner gets it as libtest's `-- --skip NAME`: cargo (doctests included), nextest and the doctest
step, so an excluded test runs on neither executor. It combines with `FILTER`, which selects
first. It conflicts with `--list`, `--doctor` and `--no-tests`. `FILTER` selects doctests too,
by name, on both executors.

`--list` always uses `cargo test -- --list`; a listing is not a run.

`--no-tests` runs the checks and configured checks but skips the test suite and doctests. It is
the fast wiring pass for an agent or a hook; it needs at least one check, conflicts with
`--list`, `--retries`, `--shard`, `--filter`, `--executor` and `--doctor`, and does not update the
last-failed test state.

nextest does not run doctests. When the nextest executor is used, Crucible adds a `doctests`
step through `cargo test --doc`; a binary-only package gets a `SKIP` because Rustdoc has no
library target to test.

## Doctor

`--doctor` checks the project instead of running it:

- `cargo --version`, `git --version` and `cargo metadata` are required;
- `cargo nextest`, `cargo cpd`, `cargo fmt`, `cargo clippy`, `cargo llvm-cov` and
  `cargo mutants` are optional and reported as `SKIP` when missing; a run that asks for one
  reports it `missing`, with its install command;
- a required failure is an error, so the exit code is `2`.

The output uses the same report formats, so `--doctor --format json` is the machine-readable
version.

## Watch

`--watch` runs once, then polls the tracked and untracked files for a size or modification-time
change and runs again. `target/` and `.git/` are ignored. It is a polling watch, not a platform
event watcher; Ctrl-C stops it.

```bash
cargo crucible --watch
cargo crucible --watch --changed --format agent
```

`--watch` supports `human`, `agent`, `json`, `markdown`, `junit`, `sarif` and `ndjson`; it
refuses `pdf`, because the PDF is a file, not a stream.

## Checks

The Laravel pass is the default when the project depends on `laravel-rust` and has the standard `src/app.rs`; the rest are
opt-in. Checks run after the tests and add a step to the same report.

| Check | Command |
|---|---|
| `cpd` | `cargo cpd --format json` (plus the same `--changed=<ref>` when one was selected) |
| `fmt` | `cargo fmt --all -- --check` |
| `clippy` | `cargo clippy --workspace --all-targets -- -D warnings` |
| `coverage` | `cargo llvm-cov clean --workspace`, `cargo llvm-cov --workspace --no-report`, then its LCOV line totals |
| `mutants` | `cargo mutants --workspace`, after coverage, with PHP's score and verdict (plus `--in-diff` of the change when `--changed` was selected) |
| `typecheck` | `cargo check --workspace --all-targets` |
| `laravel` | In-process syntax analysis; requires a `laravel-rust` dependency |

`coverage` and `mutants` are integrations, not reimplementations: they invoke `cargo llvm-cov`
and `cargo mutants` as checks. They are opt-in and can be much slower than the tests themselves.

The coverage step's detail is the line total, `lines 80.00% (16/20)`, each line counted once as
in llvm-cov's LCOV and Cobertura (D-035). `--min <percent>` fails the step below that line
coverage and asks for the check by itself. The number judged is the one printed, floored at two
places as in PHP: 2 of 3 lines read `66.66%` and fail `--min 66.67`, and an uncovered line never
reads 100%. A scope with no executable line fails.

A rustc without rustup's `llvm-tools-preview`, such as Homebrew's `rust` or a Linux
distribution's, gets the first `llvm-cov` and `llvm-profdata` whose LLVM major version is
rustc's: from the PATH, Homebrew's `llvm` on macOS or Linux, or the versioned
`/usr/lib/llvm-23/bin` of Debian and Ubuntu and `/usr/lib64/llvm23/bin` of Fedora (D-061). `LLVM_COV` and `LLVM_PROFDATA`, when set, are used as they are.

`--coverage-branch` adds llvm-cov's branch total, `lines 80.00% (16/20), branches 75.00% (3/4)`,
and branch data in every report file; each operand of `&&` and `||` is a branch of its own, and
`--min` stays a line floor (D-036). llvm-cov collects branches only on a nightly toolchain:
Crucible uses the default toolchain when it is a nightly, `cargo +nightly` when rustup has one,
and otherwise errors with `rustup toolchain install nightly --component llvm-tools-preview`.

`--path-coverage` adds the path total, `paths 50.00% (8/16)`, on any toolchain (D-060).
Crucible reads each function with `syn`, records its decisions in an instrumented copy of the
workspace under `target/crucible-paths/`, and runs `cargo test --workspace --tests` there. A
path takes one arm at each `if`, `match`, `let … else`, `&&`, `||` and `?`, and each loop
skipped or once around; a call covers the route of its loops' first iteration. `--min` stays a
line floor.

`--coverage-cobertura <file>`, `--coverage-html <dir>` and `--coverage-text <file>` write
llvm-cov's own reports from the same instrumented run, creating missing parent directories, and
each asks for the coverage check. PHP's bare `--coverage-text` prints to the terminal; here the
console holds Crucible's report, so it takes a file. `--coverage-lcov <file>` writes LCOV, which
PHP does not offer but most CI coverage services read.

`--coverage-clover <file>` and `--coverage-openclover <file>` write PHP Crucible's Clover and
OpenClover documents, which llvm-cov does not produce: Crucible builds them from llvm-cov's line
hits of the same run and a reading of each source file (D-039). Every `fn` is a method, named by
its path in the file (`Counter::bump`), covered when a line of it ran, with its complexity and,
in Clover, its CRAP index; closures count toward the function they are in. Rust has no classes,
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
`<cacheDirectory>/changed.diff` (default `target/crucible`) and cargo-mutants mutates only the lines it touches.

A rerun resumes an interrupted run (D-052): when the workspace's Rust and Cargo files and the
`--changed` diff are unchanged, Crucible passes cargo-mutants' `--iterate`, keeps the previous
outcomes in the score and reports the same MSI over the whole set. If any source or test changed,
every mutant runs again, rather than only the edited file's.

`laravel` is the first framework-aware check. It is syntax-level and experimental: it does not
replace Clippy, and it needs the project to depend on `laravel-rust`. It currently reports:

- `route-handler`: a route handler that is not a function in the project;
- `duplicate-route`: a `METHOD /uri` registered twice (parameter names are normalized, `any`
  conflicts with every method, and literal `.prefix(...)` groups are composed; a dynamic prefix
  skips the check);
- `orphan-module`: a `.rs` file under `src/` that no `mod` line reaches;
- `unregistered-handler`: a public CRUD handler in `http::handlers` that no route or `resource!`
  registers;
- `unregistered-route-file`: a route file whose `routes` function no builder registration
  (`routes`, `web`, `api`, `channels`) reaches;
- `template-route`: a `route("module::handler")` string in a template that does not resolve to
  a function;
- `view-missing`: a `view("name")` string with no matching file under `resources/views`;
- `duplicate-command`: two `#[command("name")]` functions with the same command name;
- `template-target`: an `extends`, `include`, `import` or `from` template target with no matching
  file.

Rules can be ignored in `crucible.toml` (`[rust.laravel] ignore = [...]`); the Rust side falls back to Cargo metadata (`[package.metadata.crucible.laravel]` and the workspace's table) when no file exists. The step still reports how many findings it suppressed:

```toml
[rust.laravel]
ignore = ["view-missing"]
```

`[workspace.metadata.crucible.laravel]` works too; the two lists are combined. An unknown rule is
an error, not a silent no-op. `--rules` lists the names; `--explain <rule>` prints one.

cpd remains the detector. Crucible reads the `schema_version: 1` JSON summary for the step
detail and falls back to the raw tail when the schema is unknown; it does not import cpd's
scanner or duplicate its rules.

A missing tool or a non-zero exit is a failed step, never a silent pass. Unknown check names are
reported as an `Error` step naming the supported set.

## Check plugins (configured checks)

Checks live in `crucible.toml` (`[checks.<name>]`) or, when no file is present, Cargo metadata
(`[package.metadata.crucible.checks.<name>]` / `[workspace.metadata.crucible.checks.<name>]`).
This is the check-plugin surface; any tool that can be invoked as an argv and speak one of the
formats below is compatible. cpd is the reference plugin: it stays a separate crates.io tool,
is declared in configuration, and Crucible reads its `schema_version: 1` JSON. The built-in
`--check cpd` is the same contract with no config.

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

With no `crucible.toml`, the Rust side falls back to Cargo metadata
(`[workspace.metadata.crucible.checks.<name>]` / `[package.metadata.crucible.checks.<name>]`);
a root-package entry wins over a workspace entry with the same name. Configured checks run after the tests, in addition to
any `--check` names.

| Format | Contract |
|---|---|
| `exit` | The command's exit status is the whole contract |
| `cpd-json` | A `cargo cpd --format json` document, `schema_version: 1` |
| `crucible-json` | `{"schema_version":1,"findings":[{"rule","file","line","message"}]}` |

`changed = true` appends `--changed=<ref>` when a ref was selected. `timeout = <seconds>` stops
a check that runs past its deadline and fails the step with `timed out after Ns`; omit it for no
limit. `working_dir = "<dir>"` runs the check in a directory relative to the root; one that is
absolute, leaves the root or does not exist is a configuration error, which refuses the run
before any test runs, exit 2. Crucible also sets:

```text
CRUCIBLE_ROOT
CRUCIBLE_CHANGED_REF
CRUCIBLE_PACKAGES          JSON array
CRUCIBLE_CHANGED_FILES     JSON array
CRUCIBLE_RELATED_FILES     JSON array
```

The tool presents facts; Crucible owns the verdict, the message and the exit-code vote. There is
no shared crate and no dependency in either direction.

## Selection notes

- `--changed` and `--dirty` compare the working tree with `HEAD`, including untracked files.
- `--changed=<ref>` also includes committed changes since `<ref>`; the working tree is still
  included.
- `--related` maps the named files to packages; a file outside every package runs the whole
  workspace.
- `--last-failed` reads `<cacheDirectory>/last-failed.json` (default `target/crucible`). A passing run clears it; a failing
  run records the selected packages, and an empty list means the whole workspace.
- `target/` is ignored even without a `.gitignore` entry.
- A change to the workspace `Cargo.toml` or `Cargo.lock` runs the whole workspace.
- Without git, or with a reference git cannot read, Crucible runs the whole workspace rather
  than selecting nothing.
- `--check cpd` receives the same `--changed=<ref>`; cpd filters its findings to the same
  change.

## Selecting tests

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

## Order, repeat and history

`--order-by` and `--repeat` run the tests through Crucible's own executor: it builds the test
binaries, then runs each test alone, `<binary> --exact <name>`, in the package's directory with
the variables Cargo gives a running test, as nextest does. Libtest's shuffle is nightly-only and
nextest has no order, so the order is Crucible's: `random` is a Fisher–Yates shuffle over
SplitMix64, so a seed replays its permutation; `defects` runs first the tests that failed
recently (failed 5, skipped 1, each run further back counting half, ties to the shorter);
`duration` the fastest first; `size` reads `crucible(size = "small"|"medium"|"large")`.
`--retries` works there too. Doctests and Markdown tests run after, in their own steps.

Runs through Crucible's executor, nextest and `--executor cargo` keep each test's last eight
outcomes and last duration in `<cacheDirectory>/history.json` (default `target/crucible`). Libtest prints no test's time on
stable, so a Cargo run records the outcome and keeps the last duration known. A test that passed
only on a retry is listed in a `flaky` step with the runs it has been flaky in; `--fail-on-flaky`
makes that step fail.

`--profile` lists the ten slowest tests in a `profile` step, each with its time and its share of
all the tests' time; a retried test counts every attempt, an ignored one is left out, and a run
with no time prints none. Libtest gives no test's time on stable, so without nextest the run
goes through Crucible's executor, and the executor line says `profile`.

## Listing

`--list` prints the test names from `cargo test -- --list`, accepting both the
`path: test_name: test` and the `module::test_name: test` forms. `--format agent` prints one
`TEST name=...` line per test and a summary; `--format json` prints the names as a JSON
document. A runner's tests are named by the file the runner names. `--list-suites`,
`--list-groups` and `--todos` print one row each, in `human`, `agent` (`SUITE`, `GROUP`,
`TODO` lines and a summary) or `json`.
