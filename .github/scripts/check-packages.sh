#!/bin/sh
# Each crate's package, as `cargo package --list` gives it, ships the files
# its code reads at build or run time, and none of the repository's own:
# the site, the workflows, the golden runs, the oracle project.
#
# Run: sh .github/scripts/check-packages.sh
set -u
failed=0

# needs CRATE FILE...: the package of CRATE lists every FILE.
needs() {
    crate=$1; shift
    list=$(cargo package -p "$crate" --list --allow-dirty 2>/dev/null) || {
        echo "$crate: cargo package --list failed"; failed=1; return
    }
    for file in "$@"; do
        printf '%s\n' "$list" | grep -qx "$file" || { echo "$crate: does not ship $file"; failed=1; }
    done
    bad=$(printf '%s\n' "$list" | grep -E '^(site|golden|\.github|target)/' || true)
    [ -z "$bad" ] || { echo "$crate ships what must not ship:"; echo "$bad"; failed=1; }
    echo "$crate: $(printf '%s\n' "$list" | wc -l | tr -d ' ') files"
}

needs crucible-rules rules.json src/lib.rs src/embed.rs schema/config.schema.json schema/frontmatter.schema.json
needs crucible-events src/lib.rs
needs crucible-report src/lib.rs
needs crucible-php runner/runner.php runner/impact.php runner/functions.php runner/duplication.php src/lib.rs runner/src/Gen.php runner/src/Snapshot.php runner/src/MoreMatchers.php runner/src/PhpUnit/MoreAssertions.php runner/src/Double/Factory.php runner/src/Double/Mockery.php runner/src/Double/MockInterface.php runner/phpstan/extension.neon runner/phpstan/autoload.php runner/phpstan/bootstrap.php
needs crucible-js runner/runner.mjs runner/api.mjs runner/coverage.mjs runner/equals.mjs runner/events.mjs runner/load.mjs runner/vi.mjs PROTOCOL.md src/lib.rs
needs crucible-ui src/lib.rs src/map.rs src/live.rs src/report.rs src/screen.rs src/presenter.rs src/capabilities.rs src/terminal.rs
needs crucible-rust MANUAL.md src/lib.rs
needs cargo-crucible README.md src/main.rs src/lib.rs

exit $failed
