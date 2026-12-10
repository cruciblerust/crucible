# Gaps with PHP Crucible

What Rust Crucible still has to build to match PHP Crucible 2.0.0-beta.2 and the fixes after it,
PHP's D-216 to D-219. Each item starts with a decision entry in DESIGN.md.

| Area | To build |
|---|---|
| Coverage | path coverage: back with the owner, the nightly here has no MC/DC (D-051) |
| Exit policy | PHP refuses a configuration it cannot read before any test runs, exit 2 (D-219). Rust exits 2 too, measured 2026-12-10 on a `Cargo.toml` that does not parse and on `checks = 5` in `[package.metadata.crucible]`, but runs the tests first and reports the `config` error after them. |
| Design | DESIGN.md has no D-055 entry, though `--coverage-condition` and the coverage code cite it. |
