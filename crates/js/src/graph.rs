//! Which JavaScript test files a change reaches, from the project's import
//! graph, read in Rust: Oxc parses each module (TypeScript and JSX too, and
//! a `.vue` file's `<script>` blocks) and its resolver resolves each import
//! as Node and TypeScript do (package `exports`, `tsconfig` paths, a `./x.js`
//! naming `./x.ts`). No `node` and no Vite start.
//!
//! A test file reaches every project module its imports lead to: static
//! `import` and `export ... from`, `import()` and `require()` with a string.
//! Packages under `node_modules` are not followed (a change to one comes
//! with a manifest or lockfile change, which runs everything). Where the
//! graph cannot see, it does not guess: a test file with an import it cannot
//! read (`import(variable)`, a template) or resolve without being a package
//! (an alias only the bundler knows, `@/x`) reaches any change, so it runs
//! on every change, never silently not.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

use oxc_allocator::Allocator;
use oxc_ast::ast::{Argument, CallExpression, Expression};
use oxc_ast_visit::{Visit, walk};
use oxc_parser::Parser;
use oxc_resolver::{ResolveOptions, Resolver, TsconfigDiscovery};
use oxc_span::SourceType;

/// What one module imports.
#[derive(Debug, Default)]
struct Module {
    /// Project modules it imports, resolved.
    imports: Vec<PathBuf>,
    /// Whether it has an import the graph cannot follow.
    opaque: bool,
}

/// The project's modules as far as its test files reach.
pub struct Graph {
    root: PathBuf,
    resolver: Resolver,
    modules: BTreeMap<PathBuf, Module>,
}

/// The extensions a module can be loaded under, in the resolver's order.
const EXTENSIONS: &[&str] = &[
    ".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs", ".vue", ".json",
];

/// Windows canonical paths carry a `\\?\` verbatim prefix that Oxc's resolver
/// drops, so strip it before comparing paths.
fn clean(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\") {
            if let Some(unc) = rest.strip_prefix(r"UNC\") {
                return PathBuf::from(format!(r"\\{unc}"));
            }
            return PathBuf::from(rest);
        }
    }
    path.to_path_buf()
}

impl Graph {
    pub fn new(root: &Path) -> Self {
        // The resolver gives real paths; the root has to be one to hold them.
        let root = clean(&fs::canonicalize(root).unwrap_or_else(|_| root.to_owned()));
        let root = &root;
        let resolver = Resolver::new(ResolveOptions {
            cwd: Some(root.to_owned()),
            tsconfig: Some(TsconfigDiscovery::Auto),
            condition_names: vec!["import".into(), "node".into(), "default".into()],
            extensions: EXTENSIONS.iter().map(|ext| (*ext).to_owned()).collect(),
            // TypeScript's own: `./x.js` names `./x.ts` when that is the file.
            extension_alias: vec![
                (
                    ".js".into(),
                    vec![".ts".into(), ".tsx".into(), ".js".into()],
                ),
                (".mjs".into(), vec![".mts".into(), ".mjs".into()]),
                (".cjs".into(), vec![".cts".into(), ".cjs".into()]),
            ],
            ..ResolveOptions::default()
        });
        Self {
            root: root.to_owned(),
            resolver,
            modules: BTreeMap::new(),
        }
    }

    /// Every project module `test` reaches, itself included, as paths
    /// relative to the root, and whether any of them imports what the graph
    /// cannot follow.
    pub fn reach(&mut self, test: &str) -> (BTreeSet<String>, bool) {
        let mut reached = BTreeSet::new();
        let mut opaque = false;
        let entry = self
            .root
            .join(test.replace('/', std::path::MAIN_SEPARATOR_STR));
        let mut queue = VecDeque::from([clean(&entry)]);
        let mut seen = BTreeSet::new();
        while let Some(path) = queue.pop_front() {
            if !seen.insert(path.clone()) {
                continue;
            }
            reached.insert(self.relative(&path));
            if !self.modules.contains_key(&path) {
                let module = self.read(&path);
                self.modules.insert(path.clone(), module);
            }
            let module = &self.modules[&path];
            opaque |= module.opaque;
            queue.extend(module.imports.iter().cloned());
        }
        (reached, opaque)
    }

    fn relative(&self, path: &Path) -> String {
        path.strip_prefix(&self.root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/")
    }

    /// Parses `path` and resolves what it imports.
    fn read(&self, path: &Path) -> Module {
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            return Module::default();
        };
        let Ok(text) = fs::read_to_string(path) else {
            return Module::default();
        };
        let scripts = if name.ends_with(".vue") {
            vue_scripts(&text)
        } else if parsed_as_script(&name) {
            vec![(text, source_type(&name))]
        } else {
            // A stylesheet, JSON, an asset: reached, imports nothing.
            return Module::default();
        };
        let mut module = Module::default();
        for (source, kind) in scripts {
            for specifier in specifiers(&source, kind, &mut module.opaque) {
                self.follow(path, &specifier, &mut module);
            }
        }
        module
    }

    fn follow(&self, importer: &Path, specifier: &str, module: &mut Module) {
        // Built-ins and URLs are no project module.
        if specifier.starts_with("node:")
            || specifier.starts_with("http:")
            || specifier.starts_with("https:")
            || specifier.starts_with("data:")
            || specifier == "vitest"
        {
            return;
        }
        // A Vite query (`./x.svg?raw`) names the file before it.
        let bare = specifier.split(['?', '#']).next().unwrap_or(specifier);
        let bare = if bare.is_empty() { specifier } else { bare };
        match self.resolver.resolve_file(importer, bare) {
            Ok(resolution) => {
                let path = clean(&resolution.full_path());
                let inside = path.starts_with(&self.root)
                    && !path.components().any(|c| c.as_os_str() == "node_modules");
                if inside {
                    module.imports.push(path);
                }
            }
            Err(_) => {
                // A package that is not installed is a manifest's business;
                // anything else (a relative path, an alias) the graph cannot see.
                if !is_package(bare) {
                    module.opaque = true;
                }
            }
        }
    }
}

/// Whether a specifier names a package: `vue`, `@scope/pkg/sub`, not `./x`,
/// `/x`, `@/x`, `~/x` or `#x`.
fn is_package(specifier: &str) -> bool {
    let first = specifier.chars().next().unwrap_or('.');
    if matches!(first, '.' | '/' | '~' | '#') {
        return false;
    }
    match specifier.strip_prefix('@') {
        Some(scoped) => {
            scoped
                .split('/')
                .next()
                .is_some_and(|scope| !scope.is_empty())
                && scoped.contains('/')
        }
        None => true,
    }
}

fn parsed_as_script(name: &str) -> bool {
    [".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs"]
        .iter()
        .any(|ext| name.ends_with(ext))
}

fn source_type(name: &str) -> SourceType {
    SourceType::from_path(name).unwrap_or_default()
}

/// A `.vue` file's `<script>` and `<script setup>` blocks, each with the
/// language its `lang` names.
fn vue_scripts(text: &str) -> Vec<(String, SourceType)> {
    vue_blocks(text)
        .into_iter()
        .map(|(_, body, kind)| (body, kind))
        .collect()
}

/// A `.vue` file's `<script>` blocks: the line (0-based) each body starts
/// on, its text and its language.
pub(crate) fn vue_blocks(text: &str) -> Vec<(usize, String, SourceType)> {
    let mut blocks = Vec::new();
    let mut from = 0;
    while let Some(open) = text[from..].find("<script").map(|at| at + from) {
        let Some(tag_end) = text[open..].find('>').map(|at| at + open) else {
            break;
        };
        let tag = &text[open..tag_end];
        let body_start = tag_end + 1;
        let Some(close) = text[body_start..]
            .find("</script>")
            .map(|at| at + body_start)
        else {
            break;
        };
        let lang = ["tsx", "ts", "jsx"]
            .into_iter()
            .find(|lang| {
                tag.contains(&format!("lang=\"{lang}\"")) || tag.contains(&format!("lang='{lang}'"))
            })
            .unwrap_or("js");
        let line = text[..body_start].matches('\n').count();
        blocks.push((
            line,
            text[body_start..close].to_owned(),
            source_type(&format!("x.{lang}")).with_module(true),
        ));
        from = close + "</script>".len();
    }
    blocks
}

/// The module specifiers `source` imports. `opaque` is set when it has an
/// `import()` or `require()` of something that is not a string.
fn specifiers(source: &str, kind: SourceType, opaque: &mut bool) -> Vec<String> {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, kind).parse();
    if parsed.fatal_error {
        // A module that does not parse cannot say what it imports.
        *opaque = true;
        return Vec::new();
    }
    let mut found: Vec<String> = parsed
        .module_record
        .requested_modules
        .keys()
        .map(|specifier| specifier.as_str().to_owned())
        .collect();
    let mut calls = Calls::default();
    calls.visit_program(&parsed.program);
    found.extend(calls.found);
    *opaque |= calls.opaque;
    found.sort();
    found.dedup();
    found
}

/// `import(...)` and `require(...)`: their string, or that there is none.
#[derive(Default)]
struct Calls {
    found: Vec<String>,
    opaque: bool,
}

impl Calls {
    fn take(&mut self, argument: Option<&Expression<'_>>) {
        match argument {
            Some(Expression::StringLiteral(literal)) => {
                self.found.push(literal.value.display().to_string())
            }
            Some(Expression::TemplateLiteral(template)) if template.expressions.is_empty() => {
                if let Some(quasi) = template.quasis.first() {
                    self.found.push(quasi.value.raw.to_string());
                }
            }
            _ => self.opaque = true,
        }
    }
}

impl<'a> Visit<'a> for Calls {
    fn visit_import_expression(&mut self, it: &oxc_ast::ast::ImportExpression<'a>) {
        self.take(Some(&it.source));
        walk::walk_import_expression(self, it);
    }

    fn visit_call_expression(&mut self, it: &CallExpression<'a>) {
        if let Expression::Identifier(callee) = &it.callee
            && callee.name == "require"
        {
            self.take(it.arguments.first().and_then(Argument::as_expression));
        }
        walk::walk_call_expression(self, it);
    }
}

/// The test files of `tests` that `changed` (paths relative to the root)
/// reaches, in their order.
pub fn affected(root: &Path, tests: &[String], changed: &[String]) -> Vec<String> {
    let mut graph = Graph::new(root);
    let changed: BTreeSet<&str> = changed.iter().map(String::as_str).collect();
    tests
        .iter()
        .filter(|test| {
            let (reached, opaque) = graph.reach(test);
            opaque
                || reached
                    .iter()
                    .any(|module| changed.contains(module.as_str()))
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("crucible-js-graph-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for (path, text) in files {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        root
    }

    fn tests(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| (*n).to_owned()).collect()
    }

    #[test]
    fn a_change_selects_the_tests_its_importers_lead_to() {
        let root = project(
            "basic",
            &[
                ("src/a.ts", "export const a = 1;\n"),
                (
                    "src/b.ts",
                    "import { a } from './a.js';\nexport const b = a + 1;\n",
                ),
                ("src/c.mjs", "export default 3;\n"),
                ("src/d.mjs", "module.exports = require('./c.mjs');\n"),
                (
                    "tests/b.test.ts",
                    "import { b } from '../src/b.js';\nimport { expect } from 'vitest';\n",
                ),
                (
                    "tests/c.test.mjs",
                    "const c = await import('../src/c.mjs');\n",
                ),
                ("tests/d.test.cjs", "const d = require('../src/d.mjs');\n"),
            ],
        );
        let all = tests(&["tests/b.test.ts", "tests/c.test.mjs", "tests/d.test.cjs"]);
        let got = |changed: &[&str]| affected(&root, &all, &tests(changed));
        // `./a.js` is `a.ts`, two imports away.
        assert_eq!(got(&["src/a.ts"]), ["tests/b.test.ts"]);
        // import() and require() are followed.
        assert_eq!(
            got(&["src/c.mjs"]),
            ["tests/c.test.mjs", "tests/d.test.cjs"]
        );
        // A test file reaches itself.
        assert_eq!(got(&["tests/d.test.cjs"]), ["tests/d.test.cjs"]);
        // A module no test reaches selects nothing.
        assert!(got(&["src/unused.ts"]).is_empty());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_vue_component_and_tsconfig_paths_are_followed() {
        let root = project(
            "vue",
            &[
                (
                    "tsconfig.json",
                    r#"{"compilerOptions": {"baseUrl": ".", "paths": {"~lib/*": ["src/lib/*"]}}}"#,
                ),
                (
                    "src/lib/format.ts",
                    "export const f = (n: number) => String(n);\n",
                ),
                (
                    "src/Counter.vue",
                    "<template><b>{{ n }}</b></template>\n<script setup lang=\"ts\">\nimport { f } from '~lib/format';\nconst n: number = 1;\n</script>\n",
                ),
                ("src/style.css", "b { color: red }\n"),
                (
                    "tests/Counter.test.ts",
                    "import Counter from '../src/Counter.vue';\nimport '../src/style.css';\n",
                ),
                ("tests/other.test.ts", "export {};\n"),
            ],
        );
        let all = tests(&["tests/Counter.test.ts", "tests/other.test.ts"]);
        assert_eq!(
            affected(&root, &all, &tests(&["src/lib/format.ts"])),
            ["tests/Counter.test.ts"]
        );
        assert_eq!(
            affected(&root, &all, &tests(&["src/style.css"])),
            ["tests/Counter.test.ts"]
        );
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn what_the_graph_cannot_see_runs_on_every_change() {
        let root = project(
            "opaque",
            &[
                ("src/a.ts", "export const a = 1;\n"),
                ("tests/alias.test.ts", "import x from '@/a';\n"),
                (
                    "tests/dynamic.test.ts",
                    "const name = 'a';\nawait import(`../src/${name}.ts`);\n",
                ),
                (
                    "tests/package.test.ts",
                    "import { ref } from 'not-installed';\n",
                ),
            ],
        );
        let all = tests(&[
            "tests/alias.test.ts",
            "tests/dynamic.test.ts",
            "tests/package.test.ts",
        ]);
        assert_eq!(
            affected(&root, &all, &tests(&["src/elsewhere.ts"])),
            ["tests/alias.test.ts", "tests/dynamic.test.ts"]
        );
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_package_is_told_from_a_path_and_an_alias() {
        for package in ["vue", "vue/server-renderer", "@vue/test-utils", "lodash-es"] {
            assert!(is_package(package), "{package}");
        }
        for not in ["./x", "../x", "/x", "@/x", "~/x", "#x", "~lib/x"] {
            assert!(!is_package(not), "{not}");
        }
    }
}
