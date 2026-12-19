# Breaking changes: the namespaced shape (config schema 2)

This release makes the project shape explicit and machine-bound:

- `crucible.toml` is split into shared top-level keys and side-owned tables (`[php]`,
  `[js]`, `[rust]`); `[compat]` is replaced by `[scan]` glob patterns; JavaScript workers
  are named under `[js.runners.<name>]`.
- Markdown frontmatter is split into `crucible:` (engine controls) and `meta:`
  (custom context).
- Every `crucible.toml` and every frontmatter block is validated against a shipped JSON
  Schema at run time. Old keys are refused with an error that points here, not silently
  ignored.

Everything below is a mechanical replacement. For an agent migrating a project, follow the
tables in order, then run `cargo-crucible config --root .` (or `cargo-crucible --root .`)
to confirm the new shape validates.

The schemas are published at:

- `https://cruciblerust.github.io/crucible/schema/config.schema.json`
- `https://cruciblerust.github.io/crucible/schema/frontmatter.schema.json`

They are shipped in `crates/rules/schema/` and served by `cargo-crucible schema config`
and `cargo-crucible schema frontmatter` (and by MCP tool `crucible_schema` with
`{"kind": "config"}` or `{"kind": "frontmatter"}`). Add this line at the top of a
project's `crucible.toml` for editor completion and validation:

```toml
#:schema https://cruciblerust.github.io/crucible/schema/config.schema.json
```

## 1. `crucible.toml`

### Before

```toml
cacheDirectory = ".crucible.cache"
tests = ["tests"]
bootstrap = "vendor/autoload.php"
declare = ["phpunit"]
source = ["app", "src"]
environment = [".env"]

[ini]
memory_limit = "1536M"

[coverage.Auth]
path = "app/Auth"
min = 100

[impact]
resources = ["tests/Browser"]

[browser]
requestHandler = "Tests\\Browser\\Handler"

[js]
runner = "scripts/vc-test/cli.mjs"
node = "node"
setupFiles = ["tests/setup.mjs"]
globals = true

[compat]
inline = true
jsFiles = true

[laravel]
ignore = ["view-missing"]

[runners.js]
argv = ["node", "-"]
format = "junit"
```

### After

```toml
#:schema https://cruciblerust.github.io/crucible/schema/config.schema.json
cacheDirectory = ".crucible.cache"
tests = ["tests"]

[scan]
php = ["app/**/*.php", "src/**/*.php"]
js = ["**/*.test.*", "**/*.spec.*"]

[php]
bootstrap = "vendor/autoload.php"
declare = ["phpunit"]
source = ["app", "src"]
environment = [".env"]

[php.ini]
memory_limit = "1536M"

[php.coverage.Auth]
path = "app/Auth"
min = 100

[php.impact]
resources = ["tests/Browser"]

[php.browser]
requestHandler = "Tests\\Browser\\Handler"

[js]
runner = "vc-test"
node = "node"
setupFiles = ["tests/setup.mjs"]
globals = true

[js.runners.vc-test]
script = "scripts/vc-test/cli.mjs"

[rust.laravel]
ignore = ["view-missing"]

[rust.runners.js]
argv = ["node", "-"]
format = "junit"
```

### TOML replacement table

| Old | New |
|---|---|
| top-level `bootstrap` | `[php] bootstrap` |
| top-level `declare` | `[php] declare` |
| top-level `source` | `[php] source` |
| top-level `environment` | `[php] environment` |
| top-level `[ini]` | `[php.ini]` |
| top-level `[coverage.<name>]` | `[php.coverage.<name>]` |
| top-level `[impact]` | `[php.impact]` |
| top-level `[browser]` | `[php.browser]` |
| top-level `[laravel]` | `[rust.laravel]` |
| top-level `[runners.<name>]` | `[rust.runners.<name>]` |
| `[compat] inline = true` | `[scan] php = ["<each source folder>/**/*.php"]` (list every folder the old `source` held, or the folder the inline files live under) |
| `[compat] jsFiles = true` | `[scan] js = ["**/*.test.*", "**/*.spec.*"]` |
| remove `[compat]` | discovery is absent unless `[scan]` names patterns |
| `[js] runner = "scripts/vc-test/cli.mjs"` | `[js] runner = "vc-test"` + `[js.runners.vc-test] script = "scripts/vc-test/cli.mjs"` |
| `[js] node = "node"` | unchanged (also usable as `[js.runners.<name>] node`, which overrides it) |
| `typeTests = ...` | remove; any `types` fence under the PHP test paths self-selects |
| `[checks.*]` | unchanged (PHP tools `command`/`phpstan`/`phpcpd`; Rust `argv`/`format`) |
| `[plugins.*]` | unchanged |
| `cacheDirectory`, `tests` | unchanged (shared top-level keys) |
| `[js] setupFiles`, `globals`, `testTimeout`, `hookTimeout`, `environment`, `include`, `exclude`, `alias`, `define`, `clearMocks`, `resetMocks`, `restoreMocks`, `unstubGlobals` | unchanged |

Notes:

- `[js] runner` is now `"built-in"` (the default) or the name of an entry under
  `[js.runners.<name>]`. A raw script path is refused.
- `[scan] php` patterns are relative to the project root and scan the tree independently of
  `tests`: only matching `.php` files that hold `#[Check]` or `@crucible` become inline
  tests. Hidden folders, `node_modules`, `vendor` and `target` are skipped. Without
  `[scan] php` no inline `.php` test is discovered.
- `[scan] js` patterns are relative to the project root and scan the tree independently of
  `tests` (same skipped folders) for standalone JavaScript script files. `[js]
  include`/`exclude` still filter after discovery, so a custom standalone filename must
  both match a `[scan] js` pattern and pass `[js] include`. Markdown `js`/`ts` cells are
  discovered under the configured test paths and are only filtered by
  `[js] include`/`exclude`.
- `migrate-config` writes the new shape: `[php]`, a named `vc-test` runner under
  `[js.runners]`, and `[scan] js` when standalone test files exist.
- The Rust-side Cargo metadata fallback is unchanged (`[package.metadata.crucible]` /
  `[workspace.metadata.crucible]` still read `crucible.laravel`, `crucible.runners`,
  `crucible.checks`, `crucible.plugins`).

## 2. Frontmatter

Engine keys move under `crucible:`; arbitrary custom context moves under `meta:`.
A flat frontmatter block is refused:

```text
frontmatter uses the old flat shape (found `uses`): put engine keys under `crucible:`
and custom context under `meta:` — see BREAKING-CHANGES.md
```

### Before

```yaml
---
uses: [Tests\TestCase]
group: [fast]
skip: false
vars:
  source: src
  threshold: 3
tags: [auth, "ticket:PROJ-123"]
refs:
  ticket: PROJ-123
fixtures:
  admin:
    value: { id: 1 }
cells:
  totals:
    skip: "work in progress"
    vars:
      source: totals
cache: false
owner: team
---
```

### After

```yaml
---
crucible:
  uses: [Tests\TestCase]
  group: [fast]
  skip: false
  vars:
    source: src
    threshold: 3
  tags: [auth, "ticket:PROJ-123"]
  refs:
    ticket: PROJ-123
  fixtures:
    admin:
      value: { id: 1 }
  cells:
    totals:
      skip: "work in progress"
      vars:
        source: totals
  cache: false
meta:
  owner: team
---
```

### Frontmatter replacement table

| Old top-level key | New place |
|---|---|
| `uses` | `crucible.uses` |
| `datasets` | `crucible.datasets` |
| `group` | `crucible.group` |
| `skip` | `crucible.skip` |
| `alone` | `crucible.alone` |
| `tags` | `crucible.tags` |
| `refs` | `crucible.refs` |
| `vars` | `crucible.vars` |
| `fixtures` | `crucible.fixtures` |
| `cells` | `crucible.cells` |
| `cache` | `crucible.cache` |
| any other key (custom context) | `meta.<key>` |

Inside `crucible.cells.<anchor>`, the cell's own keys are **not** wrapped in another
`crucible:` — they are the same control names directly under the anchor
(`crucible.cells.totals.skip`, `crucible.cells.totals.vars.source`).

Rules:

- Only `crucible` and `meta` are allowed at the top level of frontmatter.
- Unknown keys inside `crucible` are refused by the schema.
- `meta` cannot use reserved names (`uses`, `datasets`, `group`, `skip`, `alone`, `tags`,
  `refs`, `vars`, `fixtures`, `cells`, `cache`, `js_runner`, `crucible`, `meta`).
- `vars` still promote to closure parameters and top-level `meta()`/`context` keys, so
  `meta('source')` and `function (string $source)` keep working after the move.
- `meta('refs.ticket')` and `meta('tags')` keep working because `crucible.refs` and
  `crucible.tags` are folded into the same flat context the tests read.
- Old run-declaration keys left at the top level (`bootstrap`, `declare`, `source`, `ini`,
  `environment`, `coverage`, `checks`, `impact`, `js`, `browser`, `plugins`,
  `cacheDirectory`, `tests`, `typeTests`, `compat`) are not frontmatter context: root
  `crucible.md` still warns about them and points at `crucible.toml`, and they are
  ignored.

## 3. Per-document JavaScript runner: `crucible.js_runner`

New in this shape: a document (or an ancestor scope) can pick its JavaScript worker while
the project default stays `[js] runner`:

```toml
[js]
runner = "built-in"          # default when omitted

[js.runners.vc-test]
script = "scripts/vc-test/cli.mjs"
node = "node"                # optional; overrides [js] node for this runner
```

````md
---
crucible:
  js_runner: vc-test
---

# Runs its js/ts fences through scripts/vc-test/cli.mjs

```js
import { expect, it } from 'vitest';
it('adds', () => { expect(1 + 1).toBe(2); });
```
````

Precedence: `[js] runner` < root/ancestor scope `crucible.js_runner` < the document's
`crucible.js_runner`. Use `built-in` to opt a document back to Crucible's runner when the
project default is external. The value applies to the whole document (one Markdown
document compiles to one module on one worker); standalone `.test.*`/`.spec.*` files use
the project default. An unknown name refuses the run naming the file and the known
runners.

## 4. JSON Schema is now part of runtime validation

- `crates/rules/schema/config.schema.json` and
  `crates/rules/schema/frontmatter.schema.json` are the source of truth for allowed keys,
  types, enums and required fields. The same files are published under `site/schema/`.
- `crucible_rules::config::read_path` validates `crucible.toml` against the config schema;
  the PHP/JS loader parses its shape first (for specific errors such as a check naming two
  tools), then validates the same document against the schema so `[rust]` tables and
  unknown keys cannot slip through.
- `crucible_rules::frontmatter::frontmatter_values` validates Markdown frontmatter against
  the frontmatter schema; the PHP runner mirrors the same checks.
- `cargo-crucible schema [config|frontmatter]` prints either schema.
- MCP `crucible_schema` returns the schema (`{"kind": "config"}` default, or
  `"frontmatter"`).
- `cargo-crucible config` and MCP `crucible_config` now print normalized document
  **schema 2**: `scan`, `js.runner`, `js.runners` are included beside the JS test options
  and defaults.
- `cargo-crucible --capabilities` advertises `schema` and `jsRunners` (`builtIn`,
  `named`, `perFile`).

## 5. Agent checklist

1. Replace `crucible.toml`:
   - move `bootstrap`, `declare`, `source`, `environment` under `[php]`;
   - move `[ini]` → `[php.ini]`, `[coverage.*]` → `[php.coverage.*]`,
     `[impact]` → `[php.impact]`, `[browser]` → `[php.browser]`;
   - move `[laravel]` → `[rust.laravel]`, `[runners.*]` → `[rust.runners.*]`;
   - replace `[compat]` with `[scan]` (`php = ["<folders>/**/*.php"]` for inline tests,
     `js = ["**/*.test.*", "**/*.spec.*"]` for standalone JS files);
   - rewrite every `[js] runner = "<script path>"` as `[js] runner = "<name>"` plus
     `[js.runners.<name>] script = "<script path>"`;
   - delete `typeTests` if present.
2. Rewrite every frontmatter block (root, directory scopes and test documents):
   - wrap engine keys (`uses`, `datasets`, `group`, `skip`, `alone`, `tags`, `refs`, `vars`,
     `fixtures`, `cells`, `cache`) under `crucible:`;
   - move every other custom key under `meta:`;
   - leave cell override keys directly under their anchor inside `crucible.cells`.
3. Optional: add `#:schema https://cruciblerust.github.io/crucible/schema/config.schema.json`
   at the top of `crucible.toml`, and use `crucible.js_runner` where a document needs a
   different JavaScript worker.
4. Run `cargo-crucible config --root .` (or the project's normal run). Schema errors name
   the exact path (for example `js.runners.vc-test.script` or `php.bootstrap`).
