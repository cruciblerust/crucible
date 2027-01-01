//! The test catalog (D-045, D-046): every test Cargo can run, with the id
//! Cargo runs it by, the file and line it is declared on, and the marks a
//! selection reads.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Serialize;

/// A test target, as a test id names it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Target {
    Lib,
    Bin(String),
    Test(String),
    Example(String),
    Bench(String),
    Doc,
    Markdown,
    /// A runner's tests (D-044), by the runner's name.
    Runner(String),
}

impl Target {
    /// The target from Cargo's `kind` list and name.
    pub fn from_cargo(kinds: &[String], name: &str) -> Option<Self> {
        let name = name.to_string();
        kinds.iter().find_map(|kind| match kind.as_str() {
            "lib" | "rlib" | "dylib" | "cdylib" | "staticlib" | "proc-macro" => Some(Self::Lib),
            "bin" => Some(Self::Bin(name.clone())),
            "test" => Some(Self::Test(name.clone())),
            "example" => Some(Self::Example(name.clone())),
            "bench" => Some(Self::Bench(name.clone())),
            _ => None,
        })
    }

    /// The suite name `--testsuite` takes (D-046).
    pub fn suite(&self) -> String {
        match self {
            Self::Lib => "lib".to_string(),
            Self::Bin(name) => format!("bin:{name}"),
            Self::Test(name) => format!("test:{name}"),
            Self::Example(name) => format!("example:{name}"),
            Self::Bench(name) => format!("bench:{name}"),
            Self::Doc => "doc".to_string(),
            Self::Markdown => "md".to_string(),
            Self::Runner(name) => name.clone(),
        }
    }

    /// The target from its suite name.
    pub fn parse(suite: &str) -> Option<Self> {
        match suite.split_once(':') {
            None => match suite {
                "lib" => Some(Self::Lib),
                "doc" => Some(Self::Doc),
                "md" => Some(Self::Markdown),
                _ => None,
            },
            Some((_, "")) => None,
            Some(("bin", name)) => Some(Self::Bin(name.to_string())),
            Some(("test", name)) => Some(Self::Test(name.to_string())),
            Some(("example", name)) => Some(Self::Example(name.to_string())),
            Some(("bench", name)) => Some(Self::Bench(name.to_string())),
            Some(_) => None,
        }
    }
}

/// A `crucible(...)` mark or an `#[ignore]` reason, on a test or its modules.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Marks {
    pub groups: Vec<String>,
    pub size: Option<String>,
    pub todo: bool,
    pub assignee: Option<String>,
    pub issue: Option<String>,
    /// `Some("")` for a bare `#[ignore]`.
    pub ignored: Option<String>,
}

/// A test function found in a target's sources.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceTest {
    /// Libtest's name: the module path from the crate root, then the function.
    pub name: String,
    pub file: PathBuf,
    pub line: usize,
    pub marks: Marks,
}

/// One test of the catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Test {
    pub package: String,
    pub target: Target,
    pub name: String,
    pub file: Option<String>,
    pub line: Option<usize>,
    pub marks: Marks,
    /// The test executable Cargo built, for a test Crucible runs itself (D-047).
    pub executable: Option<PathBuf>,
}

impl Test {
    /// `<package>/<target>::<name>` (D-045).
    pub fn id(&self) -> String {
        if self.package.is_empty() {
            format!("{}::{}", self.target.suite(), self.name)
        } else {
            format!("{}/{}::{}", self.package, self.target.suite(), self.name)
        }
    }

    /// A todo (D-046): marked `crucible(todo)`, or ignored for `todo` or `wip`.
    pub fn is_todo(&self) -> bool {
        self.marks.todo
            || self.marks.ignored.as_deref().is_some_and(|reason| {
                let reason = reason.trim_start().to_ascii_lowercase();
                reason.starts_with("todo") || reason.starts_with("wip")
            })
    }
}

/// A test executable Cargo built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Artifact {
    pub package: String,
    pub target: Target,
    pub source: PathBuf,
    pub executable: PathBuf,
}

/// The test executables in `cargo test --no-run --message-format=json` output.
pub fn artifacts(json_lines: &str) -> Vec<Artifact> {
    json_lines
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|message| {
            message["reason"] == "compiler-artifact" && message["profile"]["test"] == true
        })
        .filter_map(|message| {
            let executable = message["executable"].as_str()?;
            let kinds = message["target"]["kind"]
                .as_array()?
                .iter()
                .filter_map(|kind| kind.as_str().map(str::to_string))
                .collect::<Vec<_>>();
            Some(Artifact {
                package: package_name(message["package_id"].as_str()?)?,
                target: Target::from_cargo(&kinds, message["target"]["name"].as_str()?)?,
                source: PathBuf::from(message["target"]["src_path"].as_str()?),
                executable: PathBuf::from(executable),
            })
        })
        .collect()
}

/// A package's name from its id: `…#name@version`, or `…/name#version`.
fn package_name(id: &str) -> Option<String> {
    let (url, fragment) = id.rsplit_once('#')?;
    match fragment.split_once('@') {
        Some((name, _)) => Some(name.to_string()),
        None => url.rsplit('/').next().map(str::to_string),
    }
}

/// The names in a libtest `--list --format terse` listing.
pub fn terse(listing: &str) -> Vec<String> {
    listing
        .lines()
        .filter_map(|line| line.strip_suffix(": test"))
        .map(str::to_string)
        .collect()
}

/// The file and line in a doctest's or a Markdown test's libtest name,
/// `src/lib.rs - three (line 12)`.
pub fn named_location(name: &str) -> Option<(String, usize)> {
    let (file, rest) = name.split_once(" - ")?;
    let line = rest
        .rsplit_once("(line ")?
        .1
        .strip_suffix(')')?
        .parse()
        .ok()?;
    Some((file.to_string(), line))
}

/// The test functions of the target whose root file is `root`, following
/// its `mod` declarations.
pub fn source_tests(root: &Path) -> Vec<SourceTest> {
    let mut found = Vec::new();
    let directory = root.parent().unwrap_or(Path::new("")).to_path_buf();
    walk_file(root, &directory, &[], &Marks::default(), &mut found);
    found
}

/// The tests in `file`, whose `mod name;` children live in `directory`.
fn walk_file(
    file: &Path,
    directory: &Path,
    path: &[String],
    marks: &Marks,
    found: &mut Vec<SourceTest>,
) {
    let Ok(source) = std::fs::read_to_string(file) else {
        return;
    };
    let Ok(parsed) = syn::parse_file(&source) else {
        return;
    };
    walk_items(&parsed.items, file, directory, path, marks, found);
}

fn walk_items(
    items: &[syn::Item],
    file: &Path,
    directory: &Path,
    path: &[String],
    marks: &Marks,
    found: &mut Vec<SourceTest>,
) {
    for item in items {
        match item {
            syn::Item::Fn(function) if is_test(&function.attrs) => {
                let mut name = path.to_vec();
                name.push(function.sig.ident.to_string());
                found.push(SourceTest {
                    name: name.join("::"),
                    file: file.to_path_buf(),
                    line: function.sig.fn_token.span.start().line,
                    marks: marks.with(&function.attrs),
                });
            }
            syn::Item::Mod(module) => {
                let ident = module.ident.to_string();
                let mut inner = path.to_vec();
                inner.push(ident.clone());
                let marks = marks.with(&module.attrs);
                let explicit = path_attribute(&module.attrs);
                match &module.content {
                    Some((_, items)) => {
                        let directory = match &explicit {
                            Some(explicit) => directory.join(explicit),
                            None => directory.join(&ident),
                        };
                        walk_items(items, file, &directory, &inner, &marks, found);
                    }
                    None => {
                        let child = match explicit {
                            Some(explicit) => Some(directory.join(explicit)),
                            None => [
                                directory.join(format!("{ident}.rs")),
                                directory.join(&ident).join("mod.rs"),
                            ]
                            .into_iter()
                            .find(|candidate| candidate.is_file()),
                        };
                        if let Some(child) = child {
                            let owns_directory =
                                child.file_name().is_some_and(|name| name == "mod.rs");
                            let child_directory = if owns_directory {
                                child.parent().unwrap_or(directory).to_path_buf()
                            } else {
                                child.with_extension("")
                            };
                            walk_file(&child, &child_directory, &inner, &marks, found);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

/// An attribute whose path ends in `test`: `#[test]`, `#[tokio::test]`,
/// `#[laravel::test]`.
fn is_test(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path()
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "test")
    })
}

fn path_attribute(attrs: &[syn::Attribute]) -> Option<String> {
    attrs.iter().find_map(|attr| match &attr.meta {
        syn::Meta::NameValue(value) if value.path.is_ident("path") => match &value.value {
            syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Str(text),
                ..
            }) => Some(text.value()),
            _ => None,
        },
        _ => None,
    })
}

impl Marks {
    /// These marks, with the item's own added.
    fn with(&self, attrs: &[syn::Attribute]) -> Self {
        use syn::punctuated::Punctuated;

        let mut marks = self.clone();
        for attr in attrs {
            if attr.path().is_ident("ignore") {
                marks.ignored = Some(match &attr.meta {
                    syn::Meta::NameValue(value) => match &value.value {
                        syn::Expr::Lit(syn::ExprLit {
                            lit: syn::Lit::Str(text),
                            ..
                        }) => text.value(),
                        _ => String::new(),
                    },
                    _ => String::new(),
                });
                continue;
            }
            if !attr.path().is_ident("cfg_attr") {
                continue;
            }
            let Ok(metas) =
                attr.parse_args_with(Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated)
            else {
                continue;
            };
            for meta in metas.iter().skip(1) {
                let syn::Meta::List(list) = meta else {
                    continue;
                };
                if !list.path.is_ident("crucible") {
                    continue;
                }
                let Ok(entries) =
                    list.parse_args_with(Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated)
                else {
                    continue;
                };
                for entry in entries {
                    match entry {
                        syn::Meta::Path(path) if path.is_ident("todo") => marks.todo = true,
                        syn::Meta::NameValue(value) => {
                            let syn::Expr::Lit(syn::ExprLit {
                                lit: syn::Lit::Str(text),
                                ..
                            }) = &value.value
                            else {
                                continue;
                            };
                            let text = text.value();
                            if value.path.is_ident("group") {
                                marks.groups.push(text);
                            } else if value.path.is_ident("size") {
                                marks.size = Some(text);
                            } else if value.path.is_ident("assignee") {
                                marks.todo = true;
                                marks.assignee = Some(text);
                            } else if value.path.is_ident("issue") {
                                marks.todo = true;
                                marks.issue = Some(text);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        marks
    }
}

/// The tests of one built target: libtest's names, placed by its sources.
/// `workspace` makes the files relative.
pub fn target_tests(
    workspace: &Path,
    artifact: &Artifact,
    names: &[String],
    ignored: &[String],
) -> Vec<Test> {
    let found = source_tests(&artifact.source)
        .into_iter()
        .map(|test| (test.name.clone(), test))
        .collect::<BTreeMap<_, _>>();
    let ignored: std::collections::BTreeSet<&str> = ignored.iter().map(String::as_str).collect();

    names
        .iter()
        .map(|name| {
            let source = found.get(name);
            let mut marks = source.map(|test| test.marks.clone()).unwrap_or_default();
            if marks.ignored.is_none() && ignored.contains(name.as_str()) {
                marks.ignored = Some(String::new());
            }
            Test {
                executable: Some(artifact.executable.clone()),
                package: artifact.package.clone(),
                target: artifact.target.clone(),
                name: name.clone(),
                file: source.map(|test| relative(workspace, &test.file)),
                line: source.map(|test| test.line),
                marks,
            }
        })
        .collect()
}

/// `path` from `workspace`, with `/` separators.
pub fn relative(workspace: &Path, path: &Path) -> String {
    path.strip_prefix(workspace)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

#[derive(Serialize)]
struct Listed<'a> {
    id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    file: Option<&'a str>,
    name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    line: Option<usize>,
}

/// `--list-tests-json` (D-045).
pub fn listing_json(tests: &[Test]) -> String {
    let tests = tests
        .iter()
        .map(|test| Listed {
            id: test.id(),
            file: test.file.as_deref(),
            name: &test.name,
            line: test.line,
        })
        .collect::<Vec<_>>();
    serde_json::json!({ "version": 1, "tests": tests }).to_string() + "\n"
}

/// The tests declared on the last test line at or above `line` in `file`.
pub fn at_line<'a>(tests: &'a [Test], file: &str, line: usize) -> Vec<&'a Test> {
    let mut declared: Option<usize> = None;
    let mut found = Vec::new();
    for test in tests {
        if test.file.as_deref() != Some(file) {
            continue;
        }
        let Some(at) = test.line.filter(|at| *at <= line) else {
            continue;
        };
        match declared {
            Some(best) if at < best => {}
            Some(best) if at == best => found.push(test),
            _ => {
                declared = Some(at);
                found.clear();
                found.push(test);
            }
        }
    }
    found
}

/// `src/cart.rs:42` as a file and a line, when `argument` is no path as given
/// and the part before `:N` is a file under `root`.
pub fn location(root: &Path, argument: &str) -> Option<(String, usize)> {
    if root.join(argument).exists() {
        return None;
    }
    let (file, line) = argument.rsplit_once(':')?;
    let line = line.parse().ok()?;
    let file = file.strip_prefix("./").unwrap_or(file);
    root.join(file).is_file().then(|| (file.to_string(), line))
}

/// What the run's selectors ask for (D-046).
#[derive(Debug, Clone, Default)]
pub struct Selector {
    pub suites: Vec<String>,
    pub exclude_suites: Vec<String>,
    pub groups: Vec<String>,
    pub exclude_groups: Vec<String>,
    pub ids: Vec<String>,
    pub files: Vec<String>,
    pub filter: Option<String>,
    /// The configured runners' names, which are suites too.
    pub runners: Vec<String>,
}

/// What a selection runs: the tests by id, and the runners by suite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    pub tests: Vec<Test>,
    pub runners: Vec<String>,
}

impl Selector {
    /// Whether any selector is given, so the run goes through the catalog.
    pub fn is_active(&self) -> bool {
        !(self.suites.is_empty()
            && self.exclude_suites.is_empty()
            && self.groups.is_empty()
            && self.exclude_groups.is_empty()
            && self.ids.is_empty()
            && self.files.is_empty())
    }

    /// The tests and runners selected from `tests`.
    pub fn select(&self, tests: &[Test]) -> Result<Selection, String> {
        let is_runner = |suite: &String| self.runners.contains(suite);
        for suite in self.suites.iter().chain(&self.exclude_suites) {
            if Target::parse(suite).is_none() && !is_runner(suite) {
                let mut known = [
                    "lib",
                    "bin:<name>",
                    "test:<name>",
                    "example:<name>",
                    "bench:<name>",
                    "doc",
                    "md",
                ]
                .map(str::to_string)
                .to_vec();
                known.extend(self.runners.iter().cloned());
                return Err(format!(
                    "unknown test suite `{suite}`; suites: {}",
                    known.join(", ")
                ));
            }
        }

        // An option that selects Rust tests only, with runner suites alone (PHP D-125).
        let rust_only = [
            ("--group", !self.groups.is_empty()),
            ("--run-test-id", !self.ids.is_empty()),
            ("--test-files-file", !self.files.is_empty()),
        ]
        .into_iter()
        .find_map(|(option, given)| given.then_some(option));
        if let Some(option) = rust_only
            && !self.suites.is_empty()
            && self.suites.iter().all(is_runner)
        {
            return Err(format!(
                "`{option}` selects Rust tests, and `--testsuite {}` selects none",
                self.suites.join(",")
            ));
        }

        let suites: std::collections::BTreeSet<&str> =
            self.suites.iter().map(String::as_str).collect();
        let exclude_suites: std::collections::BTreeSet<&str> =
            self.exclude_suites.iter().map(String::as_str).collect();
        let groups: std::collections::BTreeSet<&str> =
            self.groups.iter().map(String::as_str).collect();
        let exclude_groups: std::collections::BTreeSet<&str> =
            self.exclude_groups.iter().map(String::as_str).collect();
        let ids: std::collections::BTreeSet<&str> = self.ids.iter().map(String::as_str).collect();
        let files: std::collections::BTreeSet<&str> =
            self.files.iter().map(String::as_str).collect();
        let selected = tests
            .iter()
            .filter(|test| !matches!(test.target, Target::Runner(_)))
            .filter(|test| {
                let suite = test.target.suite();
                (suites.is_empty() || suites.contains(suite.as_str()))
                    && !exclude_suites.contains(suite.as_str())
            })
            .filter(|test| {
                groups.is_empty()
                    || test
                        .marks
                        .groups
                        .iter()
                        .any(|group| groups.contains(group.as_str()))
            })
            .filter(|test| {
                !test
                    .marks
                    .groups
                    .iter()
                    .any(|group| exclude_groups.contains(group.as_str()))
            })
            .filter(|test| {
                let id = (!ids.is_empty()).then(|| test.id());
                ids.is_empty() || id.is_some_and(|id| ids.contains(id.as_str()))
            })
            .filter(|test| {
                files.is_empty()
                    || test
                        .file
                        .as_deref()
                        .is_some_and(|file| files.contains(file))
            })
            .filter(|test| {
                self.filter
                    .as_ref()
                    .is_none_or(|filter| test.name.contains(filter.as_str()))
            })
            .cloned()
            .collect();

        let runners = self
            .runners
            .iter()
            .filter(|runner| {
                if suites.is_empty() {
                    rust_only.is_none()
                } else {
                    suites.contains(runner.as_str())
                }
            })
            .filter(|runner| !exclude_suites.contains(runner.as_str()))
            .cloned()
            .collect();

        Ok(Selection {
            tests: selected,
            runners,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, files: &[(&str, &str)]) {
        for (path, text) in files {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
            std::fs::write(path, text).expect("write");
        }
    }

    #[test]
    fn a_target_has_a_suite_name_both_ways() {
        let kinds = |kind: &str| vec![kind.to_string()];
        for (kind, name, suite) in [
            ("lib", "app", "lib"),
            ("rlib", "app", "lib"),
            ("bin", "serve", "bin:serve"),
            ("test", "api", "test:api"),
            ("example", "demo", "example:demo"),
            ("bench", "speed", "bench:speed"),
        ] {
            let target = Target::from_cargo(&kinds(kind), name).expect(kind);
            assert_eq!(suite, target.suite());
            assert_eq!(Some(target), Target::parse(suite));
        }
        assert_eq!(Some(Target::Doc), Target::parse("doc"));
        assert_eq!(Some(Target::Markdown), Target::parse("md"));
        assert_eq!(None, Target::parse("vitest"));
        assert_eq!(
            None,
            Target::from_cargo(&kinds("custom-build"), "build-script-build")
        );
    }

    #[test]
    fn cargos_build_json_names_each_test_executable() {
        let json = r#"{"reason":"compiler-artifact","package_id":"path+file:///w/app#0.1.0","target":{"kind":["lib"],"name":"app","src_path":"/w/app/src/lib.rs"},"profile":{"test":true},"executable":"/w/target/app-1"}
{"reason":"compiler-artifact","package_id":"path+file:///w/app#0.1.0","target":{"kind":["lib"],"name":"app","src_path":"/w/app/src/lib.rs"},"profile":{"test":false},"executable":null}
{"reason":"compiler-artifact","package_id":"registry+https://github.com/rust-lang/crates.io-index#serde@1.0.0","target":{"kind":["test"],"name":"api","src_path":"/w/app/tests/api.rs"},"profile":{"test":true},"executable":"/w/target/api-2"}
{"reason":"build-finished","success":true}"#;

        assert_eq!(
            vec![
                Artifact {
                    package: "app".to_string(),
                    target: Target::Lib,
                    source: PathBuf::from("/w/app/src/lib.rs"),
                    executable: PathBuf::from("/w/target/app-1"),
                },
                Artifact {
                    package: "serde".to_string(),
                    target: Target::Test("api".to_string()),
                    source: PathBuf::from("/w/app/tests/api.rs"),
                    executable: PathBuf::from("/w/target/api-2"),
                },
            ],
            artifacts(json)
        );
    }

    #[test]
    fn a_terse_listing_and_a_named_location_are_read() {
        let listing = "tests::later: test\ntests::quick: test\nbench_it: benchmark\n\n";
        assert_eq!(vec!["tests::later", "tests::quick"], terse(listing));
        assert_eq!(
            Some(("src/lib.rs".to_string(), 12)),
            named_location("src/lib.rs - three (line 12)")
        );
        assert_eq!(
            Some(("tests/cart.crucible.md".to_string(), 3)),
            named_location("tests/cart.crucible.md - Broken (line 3)")
        );
        assert_eq!(None, named_location("tests::quick"));
    }

    #[test]
    fn a_targets_tests_are_found_through_its_modules() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = directory.path();
        write(
            root,
            &[
                (
                    "src/lib.rs",
                    "mod cart;\n#[path = \"extra/other.rs\"]\nmod other;\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    #[ignore = \"todo: wire it\"]\n    fn adds() {}\n\n    fn helper() {}\n}\n",
                ),
                (
                    "src/cart.rs",
                    "pub mod line;\n\n#[cfg(test)]\n#[cfg_attr(any(), crucible(group = \"slow\"))]\nmod tests {\n    #[tokio::test]\n    #[cfg_attr(any(), crucible(group = \"db\", size = \"large\", todo, assignee = \"ana\", issue = \"#7\"))]\n    async fn sums() {}\n}\n",
                ),
                ("src/cart/line.rs", "#[test]\nfn totals() {}\n"),
                (
                    "src/extra/other.rs",
                    "#[cfg(test)]\nmod tests {\n    #[test]\n    #[ignore]\n    fn far() {}\n}\n",
                ),
            ],
        );

        let mut found = source_tests(&root.join("src/lib.rs"));
        found.sort_by(|a, b| a.name.cmp(&b.name));

        let summary = found
            .iter()
            .map(|test| (test.name.as_str(), relative(root, &test.file), test.line))
            .collect::<Vec<_>>();
        assert_eq!(
            vec![
                ("cart::line::totals", "src/cart/line.rs".to_string(), 2),
                ("cart::tests::sums", "src/cart.rs".to_string(), 8),
                ("other::tests::far", "src/extra/other.rs".to_string(), 5),
                ("tests::adds", "src/lib.rs".to_string(), 9),
            ],
            summary
        );
        assert_eq!(
            Marks {
                groups: vec!["slow".to_string(), "db".to_string()],
                size: Some("large".to_string()),
                todo: true,
                assignee: Some("ana".to_string()),
                issue: Some("#7".to_string()),
                ignored: None,
            },
            found[1].marks
        );
        assert_eq!(Some(String::new()), found[2].marks.ignored);
        assert_eq!(Some("todo: wire it".to_string()), found[3].marks.ignored);
    }

    #[test]
    fn a_built_targets_tests_get_their_ids_files_and_lines() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = directory.path();
        write(
            root,
            &[(
                "app/src/lib.rs",
                "#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {}\n    #[test]\n    #[ignore = \"wip\"]\n    fn later() {}\n}\n",
            )],
        );
        let artifact = Artifact {
            package: "app".to_string(),
            target: Target::Lib,
            source: root.join("app/src/lib.rs"),
            executable: root.join("target/app-1"),
        };
        let names = vec![
            "tests::adds".to_string(),
            "tests::later".to_string(),
            "tests::generated".to_string(),
        ];

        let tests = target_tests(root, &artifact, &names, &["tests::later".to_string()]);

        assert_eq!(
            vec![
                (
                    "app/lib::tests::adds".to_string(),
                    Some("app/src/lib.rs"),
                    Some(4),
                    false
                ),
                (
                    "app/lib::tests::later".to_string(),
                    Some("app/src/lib.rs"),
                    Some(7),
                    true
                ),
                ("app/lib::tests::generated".to_string(), None, None, false),
            ],
            tests
                .iter()
                .map(|test| (test.id(), test.file.as_deref(), test.line, test.is_todo()))
                .collect::<Vec<_>>()
        );
    }

    fn test(name: &str, file: Option<&str>, line: Option<usize>) -> Test {
        Test {
            executable: None,
            package: "app".to_string(),
            target: Target::Lib,
            name: name.to_string(),
            file: file.map(str::to_string),
            line,
            marks: Marks::default(),
        }
    }

    #[test]
    fn the_json_listing_omits_what_has_no_value() {
        let tests = [
            test("tests::adds", Some("src/lib.rs"), Some(4)),
            test("tests::generated", None, None),
        ];

        assert_eq!(
            "{\"version\":1,\"tests\":[{\"id\":\"app/lib::tests::adds\",\"file\":\"src/lib.rs\",\"name\":\"tests::adds\",\"line\":4},{\"id\":\"app/lib::tests::generated\",\"name\":\"tests::generated\"}]}\n",
            listing_json(&tests)
        );
    }

    #[test]
    fn a_line_selects_the_test_it_is_in() {
        let tests = [
            test("a", Some("src/lib.rs"), Some(5)),
            test("b", Some("src/lib.rs"), Some(12)),
            test("c", Some("src/cart.rs"), Some(20)),
        ];
        let names = |file, line| {
            at_line(&tests, file, line)
                .iter()
                .map(|test| test.name.as_str())
                .collect::<Vec<_>>()
        };

        assert_eq!(vec!["b"], names("src/lib.rs", 13));
        assert_eq!(vec!["b"], names("src/lib.rs", 12));
        assert_eq!(vec!["a"], names("src/lib.rs", 11));
        assert!(names("src/lib.rs", 4).is_empty());
        assert_eq!(vec!["c"], names("src/cart.rs", 99));
    }

    fn marked(package: &str, target: Target, name: &str, file: &str, groups: &[&str]) -> Test {
        Test {
            executable: None,
            package: package.to_string(),
            target,
            name: name.to_string(),
            file: Some(file.to_string()),
            line: Some(1),
            marks: Marks {
                groups: groups.iter().map(|group| group.to_string()).collect(),
                ..Marks::default()
            },
        }
    }

    fn catalog() -> Vec<Test> {
        vec![
            marked("app", Target::Lib, "tests::adds", "src/lib.rs", &["fast"]),
            marked(
                "app",
                Target::Lib,
                "tests::slow_sum",
                "src/lib.rs",
                &["slow", "db"],
            ),
            marked(
                "app",
                Target::Test("api".to_string()),
                "posts",
                "tests/api.rs",
                &["db"],
            ),
            marked(
                "app",
                Target::Doc,
                "src/lib.rs - three (line 9)",
                "src/lib.rs",
                &[],
            ),
            marked(
                "app",
                Target::Runner("vitest".to_string()),
                "sums",
                "js/sum.test.mjs",
                &[],
            ),
        ]
    }

    fn run(selector: Selector) -> Result<(Vec<String>, Vec<String>), String> {
        selector.select(&catalog()).map(|selection| {
            (
                selection.tests.iter().map(Test::id).collect(),
                selection.runners,
            )
        })
    }

    fn selector() -> Selector {
        Selector {
            runners: vec!["vitest".to_string()],
            ..Selector::default()
        }
    }

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn no_selector_is_no_selection() {
        assert!(!selector().is_active());
        assert!(
            Selector {
                exclude_suites: strings(&["doc"]),
                ..selector()
            }
            .is_active()
        );
    }

    #[test]
    fn suites_select_targets_and_runners_and_exclusion_wins() {
        assert_eq!(
            Ok((strings(&["app/test:api::posts"]), strings(&["vitest"]))),
            run(Selector {
                suites: strings(&["test:api", "vitest", "lib"]),
                exclude_suites: strings(&["lib"]),
                ..selector()
            })
        );
        assert_eq!(
            Ok((
                strings(&[
                    "app/lib::tests::adds",
                    "app/lib::tests::slow_sum",
                    "app/test:api::posts"
                ]),
                strings(&["vitest"])
            )),
            run(Selector {
                exclude_suites: strings(&["doc"]),
                ..selector()
            })
        );
        assert_eq!(
            Err("unknown test suite `e2e`; suites: lib, bin:<name>, test:<name>, example:<name>, bench:<name>, doc, md, vitest".to_string()),
            run(Selector {
                suites: strings(&["e2e"]),
                ..selector()
            })
        );
    }

    #[test]
    fn groups_ids_files_and_the_filter_narrow_the_rust_tests() {
        assert_eq!(
            Ok((strings(&["app/test:api::posts"]), Vec::new())),
            run(Selector {
                groups: strings(&["db"]),
                exclude_groups: strings(&["slow"]),
                ..selector()
            })
        );
        assert_eq!(
            Ok((strings(&["app/lib::tests::adds"]), Vec::new())),
            run(Selector {
                ids: strings(&["app/lib::tests::adds", "app/lib::gone"]),
                ..selector()
            })
        );
        assert_eq!(
            Ok((
                strings(&[
                    "app/lib::tests::adds",
                    "app/lib::tests::slow_sum",
                    "app/doc::src/lib.rs - three (line 9)"
                ]),
                Vec::new()
            )),
            run(Selector {
                files: strings(&["src/lib.rs"]),
                ..selector()
            })
        );
        assert_eq!(
            Ok((strings(&["app/lib::tests::slow_sum"]), strings(&["vitest"]))),
            run(Selector {
                exclude_suites: strings(&["doc"]),
                filter: Some("slow".to_string()),
                ..selector()
            })
        );
    }

    #[test]
    fn a_rust_only_selector_with_only_a_runner_suite_is_refused() {
        assert_eq!(
            Err("`--group` selects Rust tests, and `--testsuite vitest` selects none".to_string()),
            run(Selector {
                suites: strings(&["vitest"]),
                groups: strings(&["db"]),
                ..selector()
            })
        );
    }

    #[test]
    fn a_path_with_a_line_is_a_location_only_when_it_is_no_path() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = directory.path();
        write(root, &[("src/lib.rs", ""), ("odd:3", "")]);

        assert_eq!(
            Some(("src/lib.rs".to_string(), 42)),
            location(root, "src/lib.rs:42")
        );
        assert_eq!(
            Some(("src/lib.rs".to_string(), 42)),
            location(root, "./src/lib.rs:42")
        );
        assert_eq!(None, location(root, "odd:3"));
        assert_eq!(None, location(root, "src/missing.rs:4"));
        assert_eq!(None, location(root, "adds"));
        assert_eq!(None, location(root, "src/lib.rs:x"));
    }
}
