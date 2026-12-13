#!/bin/sh
# The Rust side's baseline: BIN, a cargo-crucible or the binary that replaces it, run on the
# probe project once per option. Each run's stdout, stderr and exit code, and every file it
# writes, land in OUT, one file per run. Only what changes between two runs of one binary is
# masked: durations, the process id TeamCity's flowId carries, timestamps, the work folder,
# the machine's name, which the OTR log carries, git's version, which --doctor prints, and the
# climb back to the root that llvm-cov's HTML writes, as deep as WORK is. WORK is an empty
# folder the probe is copied into.
#
# The runs are made as in a plain terminal: the variables CI sets are cleared, so a CI runner
# records what a desk does. CARGO_TERM_COLOR=always colours nextest's blank lines, and CI=true
# changes the symbol names llvm-cov reports.
#
#     golden/rust/run.sh BIN SUBCOMMAND OUT WORK
set -u
unset CI GITHUB_ACTIONS CARGO_TERM_COLOR CARGO_INCREMENTAL
BIN=$1 SUB=$2 OUT=$3 WORK=$4
HERE=$(cd "$(dirname "$0")" && pwd)
rm -rf "$OUT" "$WORK"; mkdir -p "$OUT" "$WORK"
OUT=$(cd "$OUT" && pwd); WORK=$(cd "$WORK" && pwd)

mask() {
    sed -E \
        -e "s#$WORK#<work>#g" \
        -e 's#<hostName>[^<]*</hostName>#<hostName><host></hostName>#g' \
        -e 's#git version [0-9][^ ]*#git version <v>#g' \
        -e 's#(\.\./){3,}#<up>/#g' \
        -e "s#${WORK#/}#<work>#g" \
        -e 's#<build time="[^"]*"#<build time="<ts>"#g' \
        -e "s#flowId='[0-9]+'#flowId='<pid>'#g" \
        -e "s#thread '([^']+)' \\([0-9]+\\)#thread '\\1' (<tid>)#g" \
        -e 's#generated="[0-9]+"#generated="<t>"#g' \
        -e 's#Created: [0-9]{4}-[0-9]{2}-[0-9]{2} [0-9:]+#Created: <ts>#g' \
        -e 's#<timestamp>[^<]*</timestamp>#<timestamp><ts></timestamp>#g' \
        -e 's#[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9:.]+\+00:00#<ts>#g' \
        -e 's#(time|timestamp|duration)="[0-9.]+"#\1="<t>"#g' \
        -e 's#"(duration|duration_ms|ts|time)": ?[0-9.]+#"\1":<t>#g' \
        -e 's#duration_ms=[0-9]+#duration_ms=<t>#g' \
        -e 's#(duration|time)=[0-9.]+#\1=<t>#g' \
        -e 's#[0-9]+(\.[0-9]+)? ?(ms|s)\b#<t>#g' \
        -e 's#\[ *<t>\]#[<t>]#g' \
        -e 's#[0-9.]+%  (probe/)#<share>  \1#g' \
        -e '/^ *(Compiling|Finished|Running|Blocking|Fresh|Locking|Adding|Starting|Summary|Building) /d' \
        -e '/^ *Doc-tests /d'
}

# One test at a time, so nextest's lines come in one order; the same for every binary.
THREADS=--test-threads=1

# run NAME VARIANT ARGS...: one run, its output masked, with every file it wrote.
run() {
    name=$1; variant=$2; shift 2
    p="$WORK/$variant"
    rm -rf "$p/target/golden-files" "$p/target/golden-subscriber.ndjson"; mkdir -p "$p/target/golden-files"
    case "$1" in
        --doctor|--explain|--init|--list|--list-tests-json|--list-suites|--list-groups|--todos|--completion|--rules|--help) threads= ;;
        *) threads=$THREADS ;;
    esac
    (cd "$p" && "$BIN" $SUB "$@" $threads > "$WORK/stdout" 2> "$WORK/stderr"; echo $? > "$WORK/code")
    {
        echo "## exit $(cat "$WORK/code")"
        echo "## stdout"; mask < "$WORK/stdout"
        echo "## stderr"; mask < "$WORK/stderr"
        for f in $(cd "$p/target/golden-files" && find . -type f | LC_ALL=C sort) ; do
            echo "## file $f" | mask
            case "$f" in *.pdf) od -An -c "$p/target/golden-files/$f" ;; *) mask < "$p/target/golden-files/$f" ;; esac
        done
        if [ -f "$p/target/golden-subscriber.ndjson" ]; then echo "## subscriber"; mask < "$p/target/golden-subscriber.ndjson"; fi
    } > "$OUT/$name.txt"
}

for variant in red green; do
    cp -r "$HERE/probe" "$WORK/$variant"
    [ "$variant" = green ] && sed -i 's/add(1, 1), 3/add(1, 1), 2/' "$WORK/$variant/src/lib.rs"
    (cd "$WORK/$variant" && git init -q && git add -A && git -c user.name=probe -c user.email=probe@localhost commit -qm probe && cargo build -q --tests 2>/dev/null)
done
F=target/golden-files

run format-agent red --format agent --reproducible
run format-json red --format json --view plain --reproducible
run format-junit red --format junit --view plain --reproducible
run format-sarif red --format sarif --view plain --reproducible
run format-markdown red --format markdown --view plain --reproducible
run format-pdf red --format pdf --view plain --reproducible
run format-human red --view plain
run report-several red --view plain --reproducible --report junit=$F/j.xml --report sarif=$F/s.json --report copy=$F/plugin.json
run subscriber red --view plain --reproducible --subscriber tap
run teamcity red --teamcity
run testdox red --testdox --testdox-text $F/dox.txt --testdox-html $F/dox.html --testdox-summary $F/dox-summary.txt
run event-logs red --view plain --log-events-json $F/e.ndjson --log-events-text $F/e.txt --log-events-verbose $F/e-verbose.txt --log-otr $F/otr.xml
run list red --list
run list-tests-json red --list-tests-json
run list-suites red --list-suites
run list-groups red --list-groups
run todos red --todos
run group red --view plain --group db
run exclude-group red --view plain --exclude-group db
run exclude-filter red --view plain --exclude-filter fails
run run-test-id red --view plain --run-test-id probe/lib::tests::adds
run order-random red --view plain --order-by random --random-order-seed 7
run order-reverse red --view plain --order-by reverse
run repeat red --view plain --repeat 2 --log-events-json $F/e.ndjson
run last-failed red --view plain --last-failed
run stop-on-failure red --view plain --executor nextest --stop-on-failure
run retries-flaky red --view plain --executor nextest --retries 1 --fail-on-flaky
run shard-1 red --view plain --executor nextest --shard 1/2
run shard-2 red --view plain --executor nextest --shard 2/2
run fail-on-skipped red --view plain --exclude-filter fails --fail-on-skipped
run empty-suite red --view plain --exclude-filter adds --exclude-filter fails --exclude-filter later
run profile red --view plain --profile
run coverage green --view plain --check coverage --min 50 --coverage-clover $F/clover.xml --coverage-openclover $F/openclover.xml --coverage-cobertura $F/cobertura.xml --coverage-crap4j $F/crap4j.xml --coverage-lcov $F/lcov.info --coverage-text $F/coverage.txt --coverage-xml $F/xml --coverage-html $F/html
run path-coverage green --view plain --path-coverage
run branch-coverage green --view plain --coverage-branch
run mutants green --view plain --check mutants
run doctor red --doctor
run completion-bash red --completion bash
run rules red --rules
run explain red --explain duplicate-command
run init red --init
run help red --help
