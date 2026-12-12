<p align="center">
  <img src="site/assets/crucible.svg" alt="Crucible" width="104" height="104">
</p>

# Crucible

**One test system for PHP and Rust, written in Rust.** One agent-first loop for Laravel and for
Laravel for Rust: one binary, one set of rules, one event stream, one report.

**Version 1.0.0** · `cargo-crucible` on crates.io · Rust 1.99 or newer · PHP 8.4, 8.5 and 8.6 ·
MIT

Site: [cruciblerust.github.io/crucible](https://cruciblerust.github.io/crucible/) ·
Docs: [the manual](https://cruciblerust.github.io/crucible/docs.html#/MANUAL) ·
[DESIGN.md](DESIGN.md) · [MANUAL.md](MANUAL.md) · [HELP.md](HELP.md)

```sh
cargo install cargo-crucible
cargo crucible            # a Rust project: its Cargo tests
cargo-crucible            # a PHP project, in its root: its .crucible.md and Pest-style tests
```

## One tool, two sides

Crucible 1.0 runs a Rust project's tests through Cargo, as cargo-crucible always did, and a PHP
project's tests with a PHP runner of its own, built into the binary: no PHPUnit or Pest
installed, a project's `.crucible.md` files and the tests it wrote for Pest read as Pest means
them. Both sides share the rules, the event stream, the report formats, the readers and the
plugins, so a run reads the same on either side, in a terminal, in CI and to an agent.

Use it for:

- **a Rust project**, the loop below;
- **a PHP or Laravel project**, with selection by the class graph, coverage, browser tests
  through the project's Playwright, its Vitest, and its checks (PHPStan, phpcpd, any command) in
  one run;
- **a system made of both**, each side tested by the same tool and read the same way;
- **moving from PHP to Rust**, Laravel to Laravel for Rust: the old suite and the new one run
  under one tool, one report and one exit policy while the code moves.

| Command | Side |
|---|---|
| `cargo crucible ...` | Rust, always |
| `cargo-crucible ...` in a root with `crucible.md` or `composer.json` | PHP |
| `cargo-crucible ...` in a root with only `Cargo.toml` | Rust |

`--root DIR` names the root; otherwise it is the working directory. A root with neither file is
the PHP side.

## The Rust side

Laravel for Rust already has its own test shape: `#[laravel::test]`, an optional
`Application`, `app = factory`, the testing prelude, HTTP assertions, database
refresh, fakes and time travel. It runs under `cargo test` and `cargo nextest`,
and Cargo already compiles, discovers and runs it.

Crucible does not replace that. It gives the loop around it:

- run the affected tests, not the whole suite;
- run the checks that belong to the change (`cargo cpd`, `cargo fmt`, `cargo clippy`, opt-in
  `cargo llvm-cov` / `cargo mutants`, and the first Laravel-specific pass);
- fold everything into one report and one exit code, and with `--reproducible` write the same
  bytes for the same code, as PHP Crucible does;
- speak JSON and an agent format that costs little context, and write Markdown, JUnit, SARIF,
  NDJSON or a deterministic PDF for CI, code scanning and archives.

```sh
cargo crucible
cargo crucible --changed
cargo crucible --changed=main
cargo crucible --related src/lib.rs
cargo crucible --last-failed
cargo crucible --format agent --changed --executor nextest --retries 2 --check cpd,fmt,clippy
cargo crucible --executor nextest --shard 1/4
# Serial tests and a bounded build
cargo crucible --test-threads 1 --jobs 4
cargo crucible --check coverage
cargo crucible --check mutants
cargo crucible --check laravel
cargo crucible --no-tests --check laravel
cargo crucible --format agent --report junit=target/crucible-junit.xml
# Use the finished report instead of the live view
cargo crucible --view plain
cargo crucible --view map
# The same map, owning the alternate screen
cargo crucible --view map-fullscreen
cargo crucible --doctor
cargo crucible --watch --changed --format agent
cargo crucible --format junit > junit.xml
cargo crucible --format pdf > report.pdf
cargo crucible --list
```

A change selects Cargo packages, and the selectors (test ids, suites, groups, files) narrow to
tests. A custom harness or a `#[crucible::test]` dialect comes only if the real harness cannot
express what a test needs.

## The PHP side

```sh
cargo-crucible
cargo-crucible tests/Unit
cargo-crucible --changed
cargo-crucible --related app/Models/User.php
cargo-crucible --filter 'creates a user'
cargo-crucible --coverage
cargo-crucible --observe-types
cargo-crucible --format agent
cargo-crucible --report junit=junit.xml --testdox
cargo-crucible --order-by defects
cargo-crucible --root path/to/app --php php8.4 --jobs 4
```

A test file is Markdown, `*.crucible.md`, its code the `php` fences:

````md
# Users

```php
it('creates a user', function () {
    expect(User::create('ana')->name)->toBe('ana');
});
```
````

The project's root `crucible.md` declares the run in one `json` fence: the bootstrap, the
foreign names to answer (`phpunit`, for the Laravel and vendor code that calls them), the source
folders, PHP settings, coverage floors, checks, the Vitest and browser tiers and plugins.
Nothing is inferred from what the project installs, and an unknown key refuses the run.

PHP 8.4, 8.5 or 8.6; an older PHP refuses the run by name. Xdebug or pcov for coverage. See the
[manual](MANUAL.md), section 9.

## The shape

On the PHP side:

- **`.crucible.md`** — the test file; its code is the `php` fences, its prose says why.
- **Crucible's API, Pest's meanings** — `it`, `describe`, `expect`, datasets, hooks; a test
  written for Pest is read as Pest means it, with no Pest installed.
- **The PHPUnit names** — answered only when the run declares them, for the Laravel and vendor
  code that calls them; no way to write a test.
- **Checks** — `command`, `phpstan` and `phpcpd`, declared in the root `crucible.md`, run before
  the tests, in the same report.

On the Rust side:

- **Native `#[test]`** — orchestrated through Cargo; never reimplemented.
- **`#[laravel::test]`** — the framework's macro stays the framework's; the
  in-process pass reasons about the project around it.
- **`rstest`, `proptest`, `insta`, `tokio::test`** — composition inside a test,
  not a Crucible dialect.
- **`cargo nextest`** — the executor when installed; `--retries` and `--shard` are its options.
- **`cargo cpd`** — a check, not a dependency.
- **Check plugins** — a tool wires in through Cargo metadata as an argv +
  `exit`/`cpd-json`/`crucible-json` contract, with an optional `timeout` and `working_dir`. cpd is the reference
  plugin; no shared crate, no dylib, no dependency in either direction.

See [`DESIGN.md`](DESIGN.md) for the decisions and the rejected alternatives.

## The crates

| Crate | Job |
|---|---|
| `cargo-crucible` | The command, both sides; the one to install |
| `crucible-rules` | The rules: outcomes, history, orders, sizes, exit codes, the event envelope |
| `crucible-events` | The live event stream, one JSON object per line |
| `crucible-report` | The run report and its formats, the readers, the plugins, the coverage documents |
| `crucible-php` | The PHP side: its PHP runner, built in |
| `crucible-rust` | The Rust side: cargo, nextest, llvm-cov, cargo-mutants, `syn`, the Laravel pass |

## What 1.0 holds

- **The command line of each side.** The Rust side's options are cargo-crucible 0.1.8's, and its
  output is 0.1.8's byte for byte but for the version it names, held by 42 golden runs
  (`golden/rust`). HELP.md's two options tables are held to the two parsers by tests.
- **The exit codes**: 0, 1 and 2, the same on both sides.
- **The event stream**, version 1, and the report formats: human, agent, JSON, Markdown, JUnit,
  SARIF, NDJSON and PDF.
- **The cache formats** PHP Crucible publishes, which the PHP side writes under
  `.crucible.cache`.
- **The root `crucible.md` declarations** of the PHP side, and the `.crucible.md` test file.

## Status

Version 1.0.0. `cargo-crucible` and its five libs, requiring Rust 1.99; the PHP side runs on
PHP 8.4, 8.5 and 8.6. The Laravel pass is the default for a Laravel for Rust project; nextest,
configured checks and structured findings are in place. More framework rules are next.

## License

MIT. The Crucible name and logo are trademarks of Luciano Federico Pereira and
are not covered by the licence.
