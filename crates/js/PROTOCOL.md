# The JavaScript worker protocol

How crucible runs a project's JavaScript test files: on warm workers, each a
`node` process that runs one file after another and writes Crucible's event
stream. crucible's own runner (`runner/runner.mjs`) speaks it, and so can any
other runner a project names in its `crucible.toml`:

```toml
[js]
runner = "scripts/vc-test/cli.mjs"
node = "node"
```

Both fields are optional: without `runner`, crucible's own; without `node`,
`node` on the PATH (22.15 or newer).

## Starting

```text
node <runner> --crucible-worker <rules.json> <root> <filter>
```

- `<runner>`: the script, relative to the root. `node` starts it, so it needs
  no execute bit.
- `<rules.json>`: the rules this crucible was built with: the event names,
  the envelope, the outcomes.
- `<root>`: the project's root, also the working directory.
- `<filter>`: the run's `--filter`, or empty. A delimited pattern (`/x/i`,
  `#x#`) is a regular expression; anything else is a case-insensitive part
  of a test's id, `*` any run of characters.

`CRUCIBLE_EXCLUDE_FILTER` carries the run's `--exclude-filter` patterns, one
unit-separator (U+001F) between them, read like `<filter>`; a test whose id
matches one is left out and counted. It is absent without the option.

The environment carries `CRUCIBLE_CONFIG_FILE`, the project's `crucible.toml`
path (or empty for `--no-config`); the worker reads `[js]` from that TOML
directly, with defaults for absent keys. It also carries `NODE_COMPILE_CACHE`, a
folder under the run's cache, so V8 does not compile a module again in the next
run.

Under `--coverage` it also carries `CRUCIBLE_JS_COVERAGE`, a folder. The
worker takes V8's precise coverage (call counts, block ranges) through its
own inspector at each test's start and end, and writes, per test file, one
`<file with / as __>.v8.json`: `{"scripts": {id: {"path", "source"}},
"tests": {test id: [{"script": id, "ranges": [start, end, count, ...]}]}}`,
paths root-relative, project files only (not `node_modules`), `ranges` flat,
three numbers a range. `source` is the SHA-256 (hex) of the script's text as
V8 ran it (a Vite module with its inline source map), written once a worker
as `sources/<hash>` in the same folder: the modules each file evaluates anew
are the same text. What ran outside a test (loading the file, `beforeAll`,
`afterAll`) is in each of its
tests. A file with no `.v8.json` has no coverage, and the run says so;
crucible turns the ranges into lines (`src/coverage.rs`).

## stdin: one file a line

Each line is one test file, relative to the root. The worker runs it, then
reads the next. stdin closing means no more files: the worker exits 0.

## stdout: events and worker lines

Every line is one JSON object, either:

- an event of the rules (`crucible_events::Frame`): `ver`, `event`, `ts`,
  `seq` first, then the payload. Per file: `suite:start {file}`; per test
  `test:start {id}`, `test:output {id, output}` when it printed,
  `test:finish {id, outcome, duration, assertions, message?}`; then
  `suite:finish {file, counts, left_out}`. A test's id is
  `<file>::<describe > ... > name>`, and its outcome one the rules name
  (`pass`, `fail`, `error`, `skip`, `incomplete`, `risky`). `seq` counts per
  worker; crucible numbers the run's stream itself.
- a worker line, which has `worker` and no `event`:
  - `{"worker":"ready"}` once, when it has started and reads files (optional:
    it lets crucible time a worker's start; `via` may say what loads files);
  - `{"worker":"done","file":...,"code":...,"stderr":...}` after each file:
    `code` 0 when its tests ran, whatever they came to (their outcomes carry
    the verdict), 2 when the file did not load or a teardown threw; `stderr`
    what the file printed outside its tests.

Anything else is reported as a stray line. Nothing but these lines may reach
stdout: a test's own prints belong in its `test:output`.

## What crucible does with them

- Workers start one at a time: another starts only while the work left,
  spread over the workers running, outlasts a worker's start and its first
  file (`src/pool.rs`), up to `--jobs`.
- A worker that ends while it runs a file reports that file as broken, with
  the worker's exit status and stderr; a fresh worker runs the files left.
- A file is done when its done line comes, so a file must not read stdin.

Conformance in both repositories: Crucible's `crates/cli/tests/js.rs` and
`crates/js/tests/runner.rs` cover the built-in runner and an external worker;
vapor-chamber's `tests/vc-test-crucible-worker.test.ts` covers vc-test's side,
and its CI job `crucible-worker` runs
`scripts/vc-test/crucible-conformance.mjs` against the built `cargo-crucible`
binary with `--coverage` and `--related`.

## A file's isolation

Each file is evaluated in a module graph of its own: a project module a file
imports is evaluated anew for it, so module state never carries from one
file to the next. Packages under `node_modules`, and the process's globals,
are shared by the files a worker runs, as in a Vitest worker with isolation
off. A file that changes a global it does not restore changes it for the
files after it.
