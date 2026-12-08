# Crucible for Rust

**One agent-first loop for Laravel for Rust.**

Site: [cruciblerust.github.io/crucible](https://cruciblerust.github.io/crucible/) ·
Docs: [the manual](https://cruciblerust.github.io/crucible/docs.html#/MANUAL) ·
[DESIGN.md](DESIGN.md) · [MANUAL.md](MANUAL.md) · [HELP.md](HELP.md)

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
cargo install cargo-crucible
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

The first milestone is `cargo test` orchestration, package selection from `git` + `cargo
metadata`, the in-process Laravel pass and the configured-check contract. A custom harness or a
`#[crucible::test]` dialect comes only if the real harness cannot express what a test needs.

## The shape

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

## Status

Published on crates.io as `cargo-crucible` 0.1.5; `main` is the 0.1.6 candidate. One package,
depending on `laravel-rust` 0.2 and requiring Rust 1.99. The Laravel pass is the default for a Laravel for Rust project; nextest,
configured checks and structured findings are in place. More framework rules are next.

## License

MIT. The Crucible name and logo are trademarks of Luciano Federico Pereira and
are not covered by the licence.
