# Plan: whole-document PHP execution

Status: step 1 (the planner) and the opt-out schema (step 5) are done;
scheduling, fixtures and database work are not implemented.

Done: `Markdown::plan()` returns the shared prologue and the H2 groups with
their H3 steps, stable ids and fence line ranges. `[php] documentPlan = false`
is accepted, schema-validated and read into `Declared`, but nothing consumes it
yet because execution is unchanged. `CRUCIBLE_HEADING_GROUP` (`Asked.heading_group`)
makes the runner run only one H2 group's tests (or `prologue`); the CLI does not
set it yet.

Blockers found before Rust can schedule groups as separate processes: locks,
result cache, coverage artifacts and suite events are keyed by file, and
`Snapshot::finish` rewrites the whole snapshot file, so concurrent groups of one
document would lose each other's snapshots.

## Goal

Read each `.crucible.md` document as a whole, build an execution plan, and
avoid repeating expensive setup or data fetches when reuse is explicitly safe.
Independent H2 sections can run in parallel; the H3 steps within an H2 section
run sequentially in document order. Parallel execution must respect the run's
existing `--jobs` budget rather than starting an unbounded number of processes.

This is the default for the new execution model. Provide a `crucible.toml`
opt-out that runs the document with the existing behavior. The exact option name
and schema must be documented along with the change.

## Current behavior

The PHP runner reads and registers the document before executing its tests,
but executes its cells sequentially in one PHP process. Headings starting with
`Step` currently form an ordered chain, and documents containing them are kept
in one cell. Rust schedules PHP processes by file. Existing fixtures and
`memo()` can share explicitly requested, serializable values across workers
for one run; they do not automatically identify duplicate queries.

## Execution plan

1. Parse the entire document, respecting fenced code and source line numbers.
   Build stable H2 group and H3 step identities, frontmatter contexts, selected
   tests, explicit dependencies and shared setup before scheduling work.
2. Schedule independent H2 groups concurrently within the global worker
   budget. Run H3 steps within each group in order, preserving their state and
   test order. Define failure, filtering and dependency behavior explicitly;
   never silently skip work or change a dependency into a race.
3. Keep document-level setup and teardown, scope files, `uses()`, hooks,
   `alone()`, snapshots, browser IPC, coverage, retries, sharding, result
   caching and event/report identities correct. Group execution must report a
   single coherent document result and propagate worker failures.
4. Make shared fixture data opt-in. Compute the declared setup once at the
   intended scope and deliver a separate serializable copy to each group.
   Reuse existing fixture and memo mechanisms where suitable; avoid repeating
   the same fetch. Do not deduplicate arbitrary PHP or SQL based only on
   matching text, since it may have side effects or depend on changing state.
5. Add the TOML opt-out, schema validation and normalized configuration
   output. Document the changed heading semantics and migration from existing
   `Step` headings. An H2 named `Step` is an H2 group in the new model.

## Database and Laravel

A file-wide transaction must use one connection and be rolled back on success,
failure or cancellation. Parallel processes cannot safely use that same
connection concurrently. Preserve the requested single file-wide transaction
by running database-dependent groups sequentially when it is required; do not
silently replace it with per-group transactions or assume arbitrary SQL is
read-only. Crucible does not currently establish a file-wide database transaction
itself, so Laravel/test-suite lifecycle integration and a reliable way to know
when this constraint applies must be designed and verified.

Investigate a separate opt-in Laravel preloader: Rust supervises scheduling,
while PHP prepares the application and, where safe, forks isolated execution
on macOS and Linux. A plain Composer bootstrap is not necessarily a booted
Laravel application. Reopen inherited connections and preserve Laravel's
setup/teardown semantics; fall back to the existing runner when unavailable.
Do not make preload or transactional guarantees until tested.

## Validation and rollout

- Test concurrent H2 groups, ordered H3 steps, nested/fenced headings, unique
  IDs, shared prologue and fixture copies, worker limits and the TOML opt-out.
- Test dependencies, failed steps, selection, hooks, `alone()`, cancellation,
  snapshots, coverage, browser IPC, caches and combined reports.
- Test actual Laravel transactions, rollback and connection handling, including
  failures; test macOS and Linux, plus the non-fork fallback on Windows.
- Compare representative Laravel runs before and after, including cold and
  warm setup; report measured results without assuming a speedup.
