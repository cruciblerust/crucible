# Gaps with PHP Crucible

What Rust Crucible still has to build to match PHP Crucible 2.0.0-beta.2 and the fixes after it,
PHP's D-216 to D-219. Each item starts with a decision entry in DESIGN.md.

| Area | To build |
|---|---|
| Coverage | path coverage: back with the owner, the nightly here has no MC/DC (D-051) |
| Coverage | Clover and OpenClover: PHP counts a method covered when every line of it ran (D-217). D-039 counts it covered when any line ran, which was PHP's rule before. D-039's note that PHP repeats the project totals in each OpenClover package no longer holds: PHP sums each package, as Rust does. |
| Coverage | One number rule for every PHP report since D-217: two places, then the trailing zeros and the point dropped, so `1`, `50`, `37.5`. D-040 rounds a half up to two places and keeps the zeros, and reads PHP's old mixed output as PHP disagreeing with itself; PHP now has one rule. |
| Coverage | Crap4J's `<project>` is empty, `<project/>`, in PHP since D-217. D-040 writes the root's path there. |
| Exit policy | D-033 says a run that selects no test passes "as it does in PHP". In PHP that holds only for a run whose changes affect no test (`No tests are affected`, exit 0). A filter or suite that selects nothing is `No tests found`, exit 1. Rust's reason, a package with no tests, is its own; a `FILTER` that matches nothing is PHP's case. |
| Exit policy | PHP exits 2 for a run that cannot start (D-219): an unknown option, an option missing its value, a configuration file missing or failing to load, a missing bootstrap. An unknown suite stays 1. The options already agree: `Cli::parse_from` is clap's, which exits 2 on a usage error. What a configuration Crucible cannot read exits with is not measured here. |
| Help | No test holds HELP.md to the parser. PHP's `DocumentedOptionsTest` reads every option out of the parser and fails when HELP.md misses one or documents one the parser rejects; clap's `Command::get_arguments()` gives the same list. |
