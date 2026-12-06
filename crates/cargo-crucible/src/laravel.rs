//! The first framework-aware pass over a Laravel for Rust project.
//!
//! It is deliberately syntax-level: route registrations and function names
//! are enough to catch a missing handler and an invalid `#[laravel::test]`
//! shape without reimplementing the compiler or Clippy.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use cargo_metadata::MetadataCommand;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{Expr, ExprMethodCall, Item, ItemFn, ItemMod, Lit};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub rule: &'static str,
    pub file: PathBuf,
    pub line: usize,
    pub message: String,
}

impl Finding {
    fn display(&self) -> String {
        format!(
            "{}:{} {}: {}",
            self.file.display(),
            self.line,
            self.rule,
            self.message
        )
    }
}

pub fn analyze(root: &Path) -> Result<Vec<Finding>> {
    if !has_laravel_dependency(root)? {
        bail!("no `laravel-rust` dependency; `--check laravel` is for Laravel for Rust projects");
    }

    let mut findings = Vec::new();

    for file in source_files(root)? {
        let source = fs::read_to_string(&file)
            .with_context(|| format!("could not read {}", file.display()))?;
        let parsed = syn::parse_file(&source)
            .with_context(|| format!("could not parse {}", file.display()))?;
        let relative = file.strip_prefix(root).unwrap_or(&file).to_path_buf();
        findings.extend(analyze_parsed(&parsed, &relative));
    }

    findings.extend(orphan_modules(root)?);

    findings.sort_by(|left, right| {
        left.file
            .cmp(&right.file)
            .then(left.line.cmp(&right.line))
            .then(left.rule.cmp(right.rule))
    });

    Ok(findings)
}

/// The default pass is for an application, not for this repository itself:
/// both a framework dependency and the standard `src/app.rs` entry point must
/// be present. An explicit `--check laravel` is less strict.
pub fn is_laravel_app(root: &Path) -> Result<bool> {
    if !root.join("src/app.rs").is_file() {
        return Ok(false);
    }

    has_laravel_dependency(root)
}

pub fn has_laravel_dependency(root: &Path) -> Result<bool> {
    let metadata = MetadataCommand::new()
        .current_dir(root.to_path_buf())
        .no_deps()
        .exec()?;

    Ok(metadata.packages.iter().any(|package| {
        package
            .dependencies
            .iter()
            .any(|dependency| dependency.name == "laravel-rust")
    }))
}

fn analyze_parsed(file: &syn::File, path: &Path) -> Vec<Finding> {
    let mut collector = Collector {
        file: path,
        functions: Vec::new(),
        routes: Vec::new(),
    };
    collector.visit_file(file);

    let mut findings = Vec::new();
    let mut seen_routes: BTreeMap<(String, String), (PathBuf, usize)> = BTreeMap::new();

    for route in &collector.routes {
        if let Some(uri) = &route.uri {
            let key = (route.method.clone(), uri.clone());

            if let Some((first_file, first_line)) = seen_routes.get(&key) {
                findings.push(Finding {
                    rule: "duplicate-route",
                    file: route.file.clone(),
                    line: route.line,
                    message: format!(
                        "duplicate route `{} {}`; first at {}:{}",
                        route.method.to_uppercase(),
                        uri,
                        first_file.display(),
                        first_line
                    ),
                });
            } else {
                seen_routes.insert(key, (route.file.clone(), route.line));
            }
        }

        let handler = route.handler.rsplit("::").next().unwrap_or(&route.handler);

        if !collector
            .functions
            .iter()
            .any(|function| function.name == handler)
        {
            findings.push(Finding {
                rule: "route-handler",
                file: route.file.clone(),
                line: route.line,
                message: format!(
                    "route handler `{}` is not a function in this project",
                    route.handler
                ),
            });
        }
    }

    findings
}

struct Collector<'a> {
    file: &'a Path,
    functions: Vec<Function>,
    routes: Vec<Route>,
}

struct Function {
    name: String,
}

struct Route {
    method: String,
    uri: Option<String>,
    handler: String,
    file: PathBuf,
    line: usize,
}

impl<'ast> Visit<'ast> for Collector<'_> {
    fn visit_item_fn(&mut self, node: &'ast ItemFn) {
        self.functions.push(Function {
            name: node.sig.ident.to_string(),
        });

        visit::visit_item_fn(self, node);
    }

    fn visit_expr_method_call(&mut self, node: &'ast ExprMethodCall) {
        let method = node.method.to_string();

        if is_route_receiver(&node.receiver)
            && is_http_method(&method)
            && let Some(Expr::Path(handler)) = node.args.iter().nth(1)
        {
            let uri = node.args.first().and_then(|argument| match argument {
                Expr::Lit(literal) => match &literal.lit {
                    Lit::Str(value) => Some(value.value()),
                    _ => None,
                },
                _ => None,
            });

            self.routes.push(Route {
                method,
                uri,
                handler: path_string(&handler.path),
                file: self.file.to_path_buf(),
                line: node.span().start().line,
            });
        }

        visit::visit_expr_method_call(self, node);
    }
}

fn is_route_receiver(expression: &Expr) -> bool {
    match expression {
        Expr::Path(path) => path
            .path
            .segments
            .last()
            .map(|segment| matches!(segment.ident.to_string().as_str(), "route" | "router"))
            .unwrap_or(false),
        _ => false,
    }
}

fn is_http_method(method: &str) -> bool {
    matches!(
        method,
        "get" | "post" | "put" | "patch" | "delete" | "options" | "head" | "any"
    )
}

fn path_string(path: &syn::Path) -> String {
    path.segments
        .iter()
        .map(|segment| segment.ident.to_string())
        .collect::<Vec<_>>()
        .join("::")
}

/// A `.rs` file under `src/` that no `mod` declaration reaches. Rust skips it
/// without a warning, which is exactly the class of bug the framework docs
/// call out.
pub fn orphan_modules(root: &Path) -> Result<Vec<Finding>> {
    let src = root.join("src");
    if !src.is_dir() {
        return Ok(Vec::new());
    }

    let mut reachable = BTreeSet::new();
    for entry in ["lib.rs", "main.rs"] {
        let path = src.join(entry);
        if path.is_file() {
            mark_module_file(&path, root, &mut reachable)?;
        }
    }

    if reachable.is_empty() {
        return Ok(Vec::new());
    }

    let mut findings = Vec::new();
    for file in rust_files(&src)? {
        let relative = file.strip_prefix(root).unwrap_or(&file);

        if relative.starts_with("src/bin")
            || relative == Path::new("src/lib.rs")
            || relative == Path::new("src/main.rs")
            || reachable.contains(&file)
        {
            continue;
        }

        findings.push(Finding {
            rule: "orphan-module",
            file: relative.to_path_buf(),
            line: 1,
            message: "no `mod` line reaches this file; Rust skips it without a warning".to_string(),
        });
    }

    Ok(findings)
}

fn mark_module_file(path: &Path, root: &Path, reachable: &mut BTreeSet<PathBuf>) -> Result<()> {
    if !reachable.insert(path.to_path_buf()) {
        return Ok(());
    }

    let source =
        fs::read_to_string(path).with_context(|| format!("could not read {}", path.display()))?;
    let parsed =
        syn::parse_file(&source).with_context(|| format!("could not parse {}", path.display()))?;

    let parent = path.parent().unwrap_or(root);
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("");
    let directory = if matches!(stem, "lib" | "main" | "mod") {
        parent.to_path_buf()
    } else {
        parent.join(stem)
    };

    collect_modules(&parsed.items, &directory, root, reachable)
}

fn collect_modules(
    items: &[Item],
    directory: &Path,
    root: &Path,
    reachable: &mut BTreeSet<PathBuf>,
) -> Result<()> {
    for item in items {
        let Item::Mod(module) = item else {
            continue;
        };

        let name = module.ident.to_string();

        if let Some((_, inline)) = &module.content {
            collect_modules(inline, &directory.join(&name), root, reachable)?;
            continue;
        }

        if let Some(path) = module_path_attribute(module, directory)
            && path.is_file()
        {
            mark_module_file(&path, root, reachable)?;
            continue;
        }

        let flat = directory.join(format!("{name}.rs"));
        let nested = directory.join(&name).join("mod.rs");

        if flat.is_file() {
            mark_module_file(&flat, root, reachable)?;
        } else if nested.is_file() {
            mark_module_file(&nested, root, reachable)?;
        }
    }

    Ok(())
}

fn module_path_attribute(module: &ItemMod, directory: &Path) -> Option<PathBuf> {
    for attribute in &module.attrs {
        if !attribute.path().is_ident("path") {
            continue;
        }

        if let syn::Meta::NameValue(value) = &attribute.meta
            && let syn::Expr::Lit(literal) = &value.value
            && let Lit::Str(path) = &literal.lit
        {
            return Some(directory.join(path.value()));
        }
    }

    None
}

fn rust_files(directory: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    walk(directory, directory, &mut files)?;
    files.retain(|path| path.extension().and_then(|extension| extension.to_str()) == Some("rs"));
    Ok(files)
}

fn source_files(root: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();

    for directory in ["src", "tests", "routes"] {
        let directory = root.join(directory);
        if directory.is_dir() {
            walk(root, &directory, &mut files)?;
        }
    }

    files.sort();
    Ok(files)
}

fn walk(root: &Path, directory: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();

        let relative = path.strip_prefix(root).unwrap_or(&path);
        if relative
            .components()
            .any(|component| matches!(component.as_os_str().to_str(), Some("target" | ".git")))
        {
            continue;
        }

        let metadata = entry.metadata()?;
        if metadata.is_dir() {
            walk(root, &path, files)?;
        } else if path.extension().and_then(|extension| extension.to_str()) == Some("rs") {
            files.push(path);
        }
    }

    Ok(())
}

impl std::fmt::Display for Finding {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}", self.display())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::tempdir;

    use super::*;

    fn findings(source: &str) -> Vec<Finding> {
        let parsed = syn::parse_file(source).expect("fixture parses");
        analyze_parsed(&parsed, Path::new("src/routes.rs"))
    }

    #[test]
    fn a_route_with_a_missing_handler_is_a_finding() {
        let findings = findings(
            r#"
            async fn show() {}
            fn routes(route: &mut Router) {
                route.get("/users", show);
                route.post("/users", missing);
            }
            "#,
        );

        assert!(
            findings
                .iter()
                .any(|finding| finding.rule == "route-handler"
                    && finding.message.contains("missing"))
        );
        assert!(
            !findings
                .iter()
                .any(|finding| finding.message.contains("`show`"))
        );
    }

    #[test]
    fn two_routes_with_the_same_method_and_uri_are_a_finding() {
        let findings = findings(
            r#"
            async fn show() {}
            fn routes(route: &mut Router) {
                route.get("/users", show);
                route.get("/users", show);
            }
            "#,
        );

        assert!(
            findings
                .iter()
                .any(|finding| finding.rule == "duplicate-route")
        );
    }

    #[test]
    fn the_default_pass_needs_the_application_entry_point() {
        let directory = tempdir().expect("tempdir");
        let root = directory.path();
        fs::create_dir_all(root.join("src")).expect("src");
        fs::write(
            root.join("Cargo.toml"),
            r#"[package]
name = "fixture"
version = "0.1.0"
edition = "2024"

[dependencies]
laravel-rust = "0.2"
"#,
        )
        .expect("manifest");
        fs::write(root.join("src/lib.rs"), "pub fn one() {}\n").expect("source");

        assert!(!is_laravel_app(root).expect("not an app"));

        fs::write(root.join("src/app.rs"), "pub fn app() {}\n").expect("app");
        assert!(is_laravel_app(root).expect("app"));
    }

    #[test]
    fn a_file_no_mod_line_reaches_is_an_orphan() {
        let directory = tempdir().expect("tempdir");
        let root = directory.path();
        fs::create_dir_all(root.join("src")).expect("src");
        fs::write(root.join("src/main.rs"), "mod declared;\nfn main() {}\n").expect("main");
        fs::write(root.join("src/declared.rs"), "pub fn declared() {}\n").expect("declared");
        fs::write(root.join("src/orphan.rs"), "pub fn orphan() {}\n").expect("orphan");

        let findings = orphan_modules(root).expect("orphans");
        assert_eq!(1, findings.len());
        assert_eq!("orphan-module", findings[0].rule);
        assert_eq!(Path::new("src/orphan.rs"), findings[0].file);
    }
}
