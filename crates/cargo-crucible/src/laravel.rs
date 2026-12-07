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

#[derive(Debug, Default)]
pub struct Analysis {
    pub findings: Vec<Finding>,
    /// Findings suppressed by `crucible.laravel.ignore`.
    pub ignored: usize,
}

pub fn analyze(root: &Path) -> Result<Analysis> {
    let metadata = load_metadata(root)?;

    if !has_laravel_dependency_in(&metadata) {
        bail!("no `laravel-rust` dependency; `--check laravel` is for Laravel for Rust projects");
    }

    let ignored = ignored_rules(&metadata)?;
    let mut index = Index::default();

    for file in source_files(root)? {
        let source = fs::read_to_string(&file)
            .with_context(|| format!("could not read {}", file.display()))?;
        let parsed = syn::parse_file(&source)
            .with_context(|| format!("could not parse {}", file.display()))?;
        let relative = file.strip_prefix(root).unwrap_or(&file).to_path_buf();
        let module = module_for(root, &file);
        index.collect(&parsed, &relative, &module);
    }

    let mut findings = index.check();
    findings.extend(template_route_findings(root, &index.functions)?);
    findings.extend(template_target_findings(root)?);
    findings.extend(missing_views(root, &index.views)?);
    findings.extend(orphan_modules(root)?);

    let before = findings.len();
    findings.retain(|finding| !ignored.contains(finding.rule));

    findings.sort_by(|left, right| {
        left.file
            .cmp(&right.file)
            .then(left.line.cmp(&right.line))
            .then(left.rule.cmp(right.rule))
    });

    let ignored = before - findings.len();

    Ok(Analysis { findings, ignored })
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
    Ok(has_laravel_dependency_in(&load_metadata(root)?))
}

fn load_metadata(root: &Path) -> Result<cargo_metadata::Metadata> {
    Ok(MetadataCommand::new()
        .current_dir(root.to_path_buf())
        .no_deps()
        .exec()?)
}

fn has_laravel_dependency_in(metadata: &cargo_metadata::Metadata) -> bool {
    metadata.packages.iter().any(|package| {
        package
            .dependencies
            .iter()
            .any(|dependency| dependency.name == "laravel-rust")
    })
}

/// Every rule the pass reports, with one line on what it reports (D-031).
/// The ignore check, `--rules` and `--explain` read this table.
pub const RULES: &[(&str, &str)] = &[
    (
        "duplicate-command",
        "two `#[command(\"name\")]` functions with the same command name",
    ),
    ("duplicate-route", "a `METHOD /uri` registered twice"),
    (
        "orphan-module",
        "a `.rs` file under `src/` that no `mod` line reaches",
    ),
    (
        "route-handler",
        "a route handler that is not a function in the project",
    ),
    (
        "template-route",
        "a `route(\"module::handler\")` string in a template that does not resolve to a function",
    ),
    (
        "template-target",
        "an `extends`, `include`, `import` or `from` template target with no matching file",
    ),
    (
        "unregistered-handler",
        "a public CRUD handler in `http::handlers` that no route or `resource!` registers",
    ),
    (
        "unregistered-route-file",
        "a route file whose `routes` function no builder registration reaches",
    ),
    (
        "view-missing",
        "a `view(\"name\")` string with no matching file under `resources/views`",
    ),
];

/// The rule names, in table order.
pub fn rule_names() -> Vec<&'static str> {
    RULES.iter().map(|(name, _)| *name).collect()
}

/// The union of the workspace and root-package `crucible.laravel.ignore` arrays.
/// An unknown rule is an error: a typo must not look like a suppression.
fn ignored_rules(metadata: &cargo_metadata::Metadata) -> Result<BTreeSet<String>> {
    let mut rules = BTreeSet::new();
    collect_ignored(&metadata.workspace_metadata, &mut rules)?;

    if let Some(package) = metadata.root_package() {
        collect_ignored(&package.metadata, &mut rules)?;
    }

    for rule in &rules {
        if !rule_names().contains(&rule.as_str()) {
            bail!(
                "unknown Laravel rule `{rule}` in `crucible.laravel.ignore`; known rules: {}",
                rule_names().join(", ")
            );
        }
    }

    Ok(rules)
}

fn collect_ignored(metadata: &serde_json::Value, rules: &mut BTreeSet<String>) -> Result<()> {
    let Some(crucible) = metadata.get("crucible") else {
        return Ok(());
    };

    let Some(crucible) = crucible.as_object() else {
        bail!("`crucible` metadata must be a table");
    };

    let Some(laravel) = crucible.get("laravel") else {
        return Ok(());
    };

    let Some(laravel) = laravel.as_object() else {
        bail!("`crucible.laravel` must be a table");
    };

    let Some(ignore) = laravel.get("ignore") else {
        return Ok(());
    };

    let Some(ignore) = ignore.as_array() else {
        bail!("`crucible.laravel.ignore` must be an array of rule names");
    };

    for rule in ignore {
        let Some(rule) = rule.as_str() else {
            bail!("`crucible.laravel.ignore` entries must be strings");
        };
        rules.insert(rule.to_string());
    }

    Ok(())
}

#[derive(Default)]
struct Index {
    functions: Vec<Function>,
    routes: Vec<Route>,
    resources: Vec<Resource>,
    registered_route_paths: Vec<String>,
    views: Vec<ViewRef>,
    commands: Vec<Command>,
}

struct ViewRef {
    name: String,
    file: PathBuf,
    line: usize,
}

struct Command {
    name: String,
    file: PathBuf,
    line: usize,
}

struct Function {
    name: String,
    module: Vec<String>,
    public: bool,
    file: PathBuf,
    line: usize,
}

struct Route {
    method: String,
    uri: Option<String>,
    /// `None` for a route that renders a view or an Inertia page.
    handler: Option<String>,
    /// A group prefix was not a literal, so the effective URI is unknown.
    unknown_scope: bool,
    module: Vec<String>,
    file: PathBuf,
    line: usize,
}

struct Resource {
    module: Vec<String>,
    actions: Option<BTreeSet<String>>,
}

impl Index {
    fn collect(&mut self, file: &syn::File, path: &Path, module: &[String]) {
        let mut collector = Collector {
            file: path,
            module: module.to_vec(),
            functions: Vec::new(),
            routes: Vec::new(),
            resources: Vec::new(),
            registered_route_paths: Vec::new(),
            views: Vec::new(),
            commands: Vec::new(),
            prefixes: Vec::new(),
            unknown_prefixes: 0,
        };
        collector.visit_file(file);

        self.functions.extend(collector.functions);
        self.routes.extend(collector.routes);
        self.resources.extend(collector.resources);
        self.registered_route_paths
            .extend(collector.registered_route_paths);
        self.views.extend(collector.views);
        self.commands.extend(collector.commands);
    }

    fn check(&self) -> Vec<Finding> {
        let mut findings = Vec::new();
        let mut seen_routes: BTreeMap<String, Vec<(String, PathBuf, usize)>> = BTreeMap::new();

        for route in &self.routes {
            if let Some(uri) = &route.uri
                && !route.unknown_scope
            {
                let methods = seen_routes.entry(normalize_uri(uri)).or_default();
                let conflict = methods
                    .iter()
                    .find(|(method, _, _)| {
                        method == &route.method || method == "any" || route.method == "any"
                    })
                    .cloned();

                if let Some((first_method, first_file, first_line)) = conflict {
                    findings.push(Finding {
                        rule: "duplicate-route",
                        file: route.file.clone(),
                        line: route.line,
                        message: format!(
                            "duplicate route `{} {}`; first `{}` at {}:{}",
                            route.method.to_uppercase(),
                            uri,
                            first_method.to_uppercase(),
                            first_file.display(),
                            first_line
                        ),
                    });
                } else {
                    methods.push((route.method.clone(), route.file.clone(), route.line));
                }
            }

            if let Some(handler) = &route.handler
                && !self
                    .functions
                    .iter()
                    .any(|function| handler_matches(handler, function))
            {
                findings.push(Finding {
                    rule: "route-handler",
                    file: route.file.clone(),
                    line: route.line,
                    message: format!("route handler `{handler}` is not a function in this project"),
                });
            }
        }

        let mut seen_commands: BTreeMap<&str, (PathBuf, usize)> = BTreeMap::new();

        for command in &self.commands {
            if let Some((first_file, first_line)) = seen_commands.get(command.name.as_str()) {
                findings.push(Finding {
                    rule: "duplicate-command",
                    file: command.file.clone(),
                    line: command.line,
                    message: format!(
                        "duplicate command `{}`; first at {}:{}",
                        command.name,
                        first_file.display(),
                        first_line
                    ),
                });
            } else {
                seen_commands.insert(&command.name, (command.file.clone(), command.line));
            }
        }

        for function in &self.functions {
            if function.name == "routes"
                && self
                    .routes
                    .iter()
                    .any(|route| route.module == function.module)
                && !self
                    .registered_route_paths
                    .iter()
                    .any(|path| handler_matches(path, function))
            {
                findings.push(Finding {
                    rule: "unregistered-route-file",
                    file: function.file.clone(),
                    line: function.line,
                    message: format!(
                        "route file `{}::routes` is not registered on the application",
                        function.module.join("::")
                    ),
                });
            }
        }

        for function in &self.functions {
            if !function.public
                || !is_handler_module(&function.module)
                || !is_standard_action(&function.name)
            {
                continue;
            }

            let route_registered = self.routes.iter().any(|route| {
                route
                    .handler
                    .as_deref()
                    .is_some_and(|handler| handler_matches(handler, function))
            });
            let resource_registered = self.resources.iter().any(|resource| {
                function.module.ends_with(&resource.module)
                    && resource
                        .actions
                        .as_ref()
                        .is_none_or(|actions| actions.contains(&function.name))
            });

            if !route_registered && !resource_registered {
                findings.push(Finding {
                    rule: "unregistered-handler",
                    file: function.file.clone(),
                    line: function.line,
                    message: format!(
                        "public handler `{}::{}` is not registered by a route or resource",
                        function.module.join("::"),
                        function.name
                    ),
                });
            }
        }

        findings
    }
}

struct Collector<'a> {
    file: &'a Path,
    module: Vec<String>,
    functions: Vec<Function>,
    routes: Vec<Route>,
    resources: Vec<Resource>,
    registered_route_paths: Vec<String>,
    views: Vec<ViewRef>,
    commands: Vec<Command>,
    prefixes: Vec<String>,
    unknown_prefixes: usize,
}

impl<'ast> Visit<'ast> for Collector<'_> {
    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        if let Some((_, items)) = &node.content {
            self.module.push(node.ident.to_string());
            for item in items {
                self.visit_item(item);
            }
            self.module.pop();
        }
    }

    fn visit_item_fn(&mut self, node: &'ast ItemFn) {
        let line = node.sig.ident.span().start().line;

        self.functions.push(Function {
            name: node.sig.ident.to_string(),
            module: self.module.clone(),
            public: matches!(node.vis, syn::Visibility::Public(_)),
            file: self.file.to_path_buf(),
            line,
        });

        for attribute in &node.attrs {
            if let Some(name) = command_name(attribute) {
                self.commands.push(Command {
                    name,
                    file: self.file.to_path_buf(),
                    line,
                });
            }
        }

        visit::visit_item_fn(self, node);
    }

    fn visit_macro(&mut self, node: &'ast syn::Macro) {
        if node
            .path
            .segments
            .last()
            .map(|segment| segment.ident == "resource")
            .unwrap_or(false)
        {
            let (module, actions) = parse_resource(node.tokens.clone());
            self.resources.push(Resource { module, actions });
        }
    }

    fn visit_expr_method_call(&mut self, node: &'ast ExprMethodCall) {
        let method = node.method.to_string();

        if is_route_receiver(&node.receiver)
            && is_http_method(&method)
            && let Some(second) = node.args.get(1)
        {
            // An inline closure is a real route but has no path to resolve.
            let handler = match second {
                Expr::Path(handler) => Some(path_string(&handler.path)),
                _ => None,
            };
            let (uri, unknown_scope) = self.scoped(node.args.first().and_then(string_literal));

            self.routes.push(Route {
                method: method.clone(),
                uri,
                handler,
                unknown_scope,
                module: self.module.clone(),
                file: self.file.to_path_buf(),
                line: node.span().start().line,
            });
        }

        if is_route_receiver(&node.receiver)
            && matches!(method.as_str(), "view" | "inertia")
            && let Some(uri) = node.args.first().and_then(string_literal)
        {
            let (uri, unknown_scope) = self.scoped(Some(uri));

            self.routes.push(Route {
                method: "get".to_string(),
                uri,
                handler: None,
                unknown_scope,
                module: self.module.clone(),
                file: self.file.to_path_buf(),
                line: node.span().start().line,
            });
        }

        // The application builder registers route files with `routes`/`with_routes`
        // or with the route-file verbs `web`, `api` and `channels`.
        if matches!(
            method.as_str(),
            "routes" | "with_routes" | "web" | "api" | "channels"
        ) {
            for argument in &node.args {
                if let Expr::Path(path) = argument {
                    self.registered_route_paths.push(path_string(&path.path));
                }
            }
        }

        if method == "view" {
            let view = match (node.args.first(), node.args.get(1)) {
                (Some(first), Some(second)) => {
                    let first = string_literal(first);
                    if first.as_deref().is_some_and(|value| value.starts_with('/')) {
                        string_literal(second)
                    } else {
                        first
                    }
                }
                (Some(first), None) => string_literal(first),
                _ => None,
            };

            if let Some(name) = view {
                self.views.push(ViewRef {
                    name,
                    file: self.file.to_path_buf(),
                    line: node.span().start().line,
                });
            }
        }

        let mut pushed_prefix = false;
        let mut unknown_prefix = false;

        if method == "group" {
            match prefix_of(&node.receiver) {
                Prefix::Known(prefix) => {
                    self.prefixes.push(prefix);
                    pushed_prefix = true;
                }
                Prefix::Unknown => {
                    self.unknown_prefixes += 1;
                    unknown_prefix = true;
                }
                Prefix::None => {}
            }
        }

        visit::visit_expr_method_call(self, node);

        if pushed_prefix {
            self.prefixes.pop();
        }
        if unknown_prefix {
            self.unknown_prefixes -= 1;
        }
    }

    fn visit_expr_call(&mut self, node: &'ast syn::ExprCall) {
        let is_view = match &*node.func {
            Expr::Path(path) => path
                .path
                .segments
                .last()
                .map(|segment| segment.ident == "view")
                .unwrap_or(false),
            _ => false,
        };

        if is_view && let Some(name) = node.args.first().and_then(string_literal) {
            self.views.push(ViewRef {
                name,
                file: self.file.to_path_buf(),
                line: node.span().start().line,
            });
        }

        visit::visit_expr_call(self, node);
    }
}

impl Collector<'_> {
    /// The effective URI and whether a dynamic prefix makes it unknowable.
    fn scoped(&self, uri: Option<String>) -> (Option<String>, bool) {
        let unknown = self.unknown_prefixes > 0;

        match uri {
            Some(uri) if !unknown => (Some(join_uri(&self.prefixes, &uri)), false),
            Some(uri) => (Some(uri), true),
            None => (None, unknown),
        }
    }
}

/// The name in a `#[command("posts:publish")]` attribute. Command structs use
/// the attribute on an `impl` block and are registered explicitly, so only the
/// literal function form is read here.
fn command_name(attribute: &syn::Attribute) -> Option<String> {
    let is_command = attribute
        .path()
        .segments
        .last()
        .map(|segment| segment.ident == "command")
        .unwrap_or(false);

    if !is_command {
        return None;
    }

    match &attribute.meta {
        syn::Meta::List(list) => syn::parse2::<syn::LitStr>(list.tokens.clone())
            .ok()
            .map(|name| name.value()),
        _ => None,
    }
}

fn string_literal(expression: &Expr) -> Option<String> {
    match expression {
        Expr::Lit(literal) => match &literal.lit {
            Lit::Str(value) => Some(value.value()),
            _ => None,
        },
        _ => None,
    }
}

fn parse_resource(tokens: proc_macro2::TokenStream) -> (Vec<String>, Option<BTreeSet<String>>) {
    let mut module = Vec::new();
    let mut actions = None;
    let mut in_actions = false;
    let mut action_set = BTreeSet::new();

    for token in tokens {
        match token {
            proc_macro2::TokenTree::Ident(ident) => {
                if in_actions {
                    action_set.insert(ident.to_string());
                } else {
                    module.push(ident.to_string());
                }
            }
            proc_macro2::TokenTree::Group(group)
                if group.delimiter() == proc_macro2::Delimiter::Brace =>
            {
                in_actions = true;
                for token in group.stream() {
                    if let proc_macro2::TokenTree::Ident(ident) = token {
                        action_set.insert(ident.to_string());
                    }
                }
            }
            _ => {}
        }
    }

    if in_actions {
        actions = Some(action_set);
    }

    (module, actions)
}

enum Prefix {
    None,
    Known(String),
    Unknown,
}

/// The literal prefix in a `.prefix("...")` chain, if the group has one.
fn prefix_of(expression: &Expr) -> Prefix {
    match expression {
        Expr::MethodCall(call) => {
            if call.method == "prefix" {
                match call.args.first().and_then(string_literal) {
                    Some(prefix) => Prefix::Known(prefix),
                    None => Prefix::Unknown,
                }
            } else {
                prefix_of(&call.receiver)
            }
        }
        _ => Prefix::None,
    }
}

fn join_uri(prefixes: &[String], uri: &str) -> String {
    let mut path = String::new();

    for part in prefixes
        .iter()
        .map(String::as_str)
        .chain(std::iter::once(uri))
    {
        let part = part.trim_matches('/');
        if part.is_empty() {
            continue;
        }

        if !path.ends_with('/') {
            path.push('/');
        }
        path.push_str(part);
    }

    if path.is_empty() {
        "/".to_string()
    } else {
        path
    }
}

/// Two URIs with different parameter names match the same request path, so
/// `/users/{user}` and `/users/{id}` are the same route for duplicate purposes.
fn normalize_uri(uri: &str) -> String {
    let mut normalized = String::with_capacity(uri.len());
    let mut depth = 0;

    for character in uri.chars() {
        match character {
            '{' if depth == 0 => {
                normalized.push_str("{}");
                depth = 1;
            }
            '{' => depth += 1,
            '}' if depth > 0 => depth -= 1,
            _ if depth == 0 => normalized.push(character),
            _ => {}
        }
    }

    normalized
}

fn handler_matches(handler: &str, function: &Function) -> bool {
    let segments = handler
        .split("::")
        .filter(|segment| !matches!(*segment, "crate" | "self"))
        .map(str::to_string)
        .collect::<Vec<_>>();
    let Some(name) = segments.last() else {
        return false;
    };

    if function.name != *name {
        return false;
    }

    if segments.len() == 1 {
        return true;
    }

    function.module.ends_with(&segments[..segments.len() - 1])
}

#[derive(Default)]
struct Views {
    stems: BTreeSet<String>,
    paths: BTreeSet<String>,
}

impl Views {
    fn contains(&self, name: &str) -> bool {
        self.stems.contains(&name.replace('.', "/")) || self.paths.contains(name)
    }
}

fn available_views(root: &Path) -> Result<Option<Views>> {
    let directory = root.join("resources/views");
    if !directory.is_dir() {
        return Ok(None);
    }

    let mut files = Vec::new();
    walk(&directory, &directory, &mut files)?;

    let mut views = Views::default();
    for file in files {
        let Ok(relative) = file.strip_prefix(&directory) else {
            continue;
        };
        let path = relative.to_string_lossy().replace('\\', "/");
        let stem = relative
            .with_extension("")
            .to_string_lossy()
            .replace('\\', "/");
        views.paths.insert(path);
        views.stems.insert(stem);
    }

    Ok(Some(views))
}

fn missing_views(root: &Path, views: &[ViewRef]) -> Result<Vec<Finding>> {
    let Some(available) = available_views(root)? else {
        return Ok(Vec::new());
    };

    Ok(views
        .iter()
        .filter(|view| !view.name.contains("::"))
        .filter(|view| !available.contains(&view.name))
        .map(|view| Finding {
            rule: "view-missing",
            file: view.file.clone(),
            line: view.line,
            message: format!("view `{}` is not a file under resources/views", view.name),
        })
        .collect())
}

fn template_route_findings(root: &Path, functions: &[Function]) -> Result<Vec<Finding>> {
    let views = root.join("resources/views");
    if !views.is_dir() {
        return Ok(Vec::new());
    }

    let mut findings = Vec::new();

    for file in template_files(&views)? {
        let text = fs::read_to_string(&file)
            .with_context(|| format!("could not read {}", file.display()))?;
        let relative = file.strip_prefix(root).unwrap_or(&file).to_path_buf();

        for (index, line) in text.lines().enumerate() {
            for name in route_names(line) {
                if !functions
                    .iter()
                    .any(|function| handler_matches(&name, function))
                {
                    findings.push(Finding {
                        rule: "template-route",
                        file: relative.clone(),
                        line: index + 1,
                        message: format!(
                            "template route `{name}` is not a function in this project"
                        ),
                    });
                }
            }
        }
    }

    Ok(findings)
}

fn template_target_findings(root: &Path) -> Result<Vec<Finding>> {
    let views = root.join("resources/views");
    if !views.is_dir() {
        return Ok(Vec::new());
    }

    let Some(available) = available_views(root)? else {
        return Ok(Vec::new());
    };

    let mut findings = Vec::new();

    for file in template_files(&views)? {
        let text = fs::read_to_string(&file)
            .with_context(|| format!("could not read {}", file.display()))?;
        let relative = file.strip_prefix(root).unwrap_or(&file).to_path_buf();

        for (target, line) in template_targets(&text) {
            if target.contains("::") || available.contains(&target) {
                continue;
            }

            findings.push(Finding {
                rule: "template-target",
                file: relative.clone(),
                line,
                message: format!("template `{target}` is not a file under resources/views"),
            });
        }
    }

    Ok(findings)
}

/// The literal `extends`, `include`, `import` and `from` targets in a
/// template. A target with `ignore missing` is deliberately absent.
fn template_targets(text: &str) -> Vec<(String, usize)> {
    let mut targets = Vec::new();
    let mut cursor = 0;

    loop {
        let tag = text[cursor..]
            .find("{%")
            .map(|index| (cursor + index, false));
        let comment = text[cursor..]
            .find("{#")
            .map(|index| (cursor + index, true));

        let (start, is_comment) = match (tag, comment) {
            (Some(tag), Some(comment)) if comment.0 < tag.0 => comment,
            (Some(tag), _) => tag,
            (None, Some(comment)) => comment,
            (None, None) => break,
        };

        if is_comment {
            let Some(end) = text[start + 2..].find("#}") else {
                break;
            };
            cursor = start + 2 + end + 2;
            continue;
        }

        let Some(end_relative) = text[start + 2..].find("%}") else {
            break;
        };
        let end = start + 2 + end_relative;
        let tag = text[start + 2..end].trim().trim_matches('-').trim();
        let line = text[..start].bytes().filter(|byte| *byte == b'\n').count() + 1;
        cursor = end + 2;

        if tag == "raw" {
            let Some(rest) = text
                .get(cursor..)
                .and_then(|rest| rest.find("{% endraw %}"))
            else {
                break;
            };
            cursor += rest + "{% endraw %}".len();
            continue;
        }

        if let Some(target) = template_target(tag) {
            targets.push((target, line));
        }
    }

    targets
}

fn template_target(tag: &str) -> Option<String> {
    if tag.contains("ignore missing") {
        return None;
    }

    let keyword = tag.split_whitespace().next()?;
    if !matches!(keyword, "extends" | "include" | "import" | "from") {
        return None;
    }

    let rest = tag[keyword.len()..].trim_start();
    quoted_literal(rest)
}

fn quoted_literal(text: &str) -> Option<String> {
    let quote = text.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }

    let rest = &text[quote.len_utf8()..];
    let end = rest.find(quote)?;
    Some(rest[..end].to_string())
}

fn template_files(directory: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    walk(directory, directory, &mut files)?;
    files.retain(|path| {
        matches!(
            path.extension().and_then(|extension| extension.to_str()),
            Some("html" | "jinja" | "md")
        )
    });
    Ok(files)
}

fn route_names(line: &str) -> Vec<String> {
    let bytes = line.as_bytes();
    let mut names = Vec::new();
    let mut index = 0;

    while index + 5 <= bytes.len() {
        let Some(relative) = line[index..].find("route") else {
            break;
        };
        let start = index + relative;
        let before = start
            .checked_sub(1)
            .and_then(|before| bytes.get(before))
            .copied();

        if before.is_some_and(|byte| byte.is_ascii_alphanumeric() || byte == b'_') {
            index = start + 5;
            continue;
        }

        let mut cursor = start + 5;
        while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
            cursor += 1;
        }

        if bytes.get(cursor) == Some(&b'!') {
            index = cursor + 1;
            continue;
        }

        if bytes.get(cursor) != Some(&b'(') {
            index = start + 5;
            continue;
        }

        cursor += 1;
        while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
            cursor += 1;
        }

        let Some(quote) = bytes
            .get(cursor)
            .copied()
            .filter(|byte| matches!(byte, b'"' | b'\''))
        else {
            index = cursor;
            continue;
        };

        cursor += 1;
        let value_start = cursor;

        while let Some(byte) = bytes.get(cursor).copied() {
            if byte == quote {
                names.push(line[value_start..cursor].to_string());
                cursor += 1;
                break;
            }
            if byte == b'\\' {
                cursor += 2;
            } else {
                cursor += 1;
            }
        }

        index = cursor;
    }

    names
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

fn is_handler_module(module: &[String]) -> bool {
    module
        .windows(2)
        .any(|window| window == ["http", "handlers"])
}

fn is_standard_action(name: &str) -> bool {
    matches!(
        name,
        "index" | "create" | "store" | "show" | "edit" | "update" | "destroy"
    )
}

fn module_for(root: &Path, file: &Path) -> Vec<String> {
    let relative = file.strip_prefix(root).unwrap_or(file);
    let mut parts = relative
        .components()
        .map(|component| component.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>();

    if parts.first().map(String::as_str) == Some("src") {
        parts.remove(0);
    }

    if let Some(last) = parts.last_mut() {
        if matches!(last.as_str(), "lib.rs" | "main.rs" | "mod.rs") {
            parts.pop();
        } else if let Some(stem) = last.strip_suffix(".rs") {
            *last = stem.to_string();
        }
    }

    parts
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

    files.retain(|path| path.extension().and_then(|extension| extension.to_str()) == Some("rs"));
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
        } else {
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
        let mut index = Index::default();
        index.collect(&parsed, Path::new("src/routes.rs"), &["routes".to_string()]);
        index.check()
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
    fn grouped_routes_with_different_prefixes_do_not_collide() {
        let findings = findings(
            r#"
            async fn show() {}
            fn routes(route: &mut Router) {
                route.prefix("/admin").group(|route| {
                    route.get("/users", show);
                });
                route.prefix("/api").group(|route| {
                    route.get("/users", show);
                });
            }
            "#,
        );

        assert!(
            !findings
                .iter()
                .any(|finding| finding.rule == "duplicate-route")
        );
    }

    #[test]
    fn grouped_routes_with_the_same_prefix_collide() {
        let findings = findings(
            r#"
            async fn show() {}
            fn routes(route: &mut Router) {
                route.prefix("/admin").group(|route| {
                    route.get("/users", show);
                });
                route.prefix("/admin").group(|route| {
                    route.get("/users", show);
                });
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
    fn nested_group_prefixes_compose() {
        let findings = findings(
            r#"
            async fn show() {}
            fn routes(route: &mut Router) {
                route.prefix("/admin").group(|route| {
                    route.prefix("/v1").group(|route| {
                        route.get("/users", show);
                    });
                });
                route.get("/admin/v1/users", show);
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
    fn a_dynamic_prefix_skips_duplicate_detection() {
        let findings = findings(
            r#"
            async fn show() {}
            fn routes(route: &mut Router, prefix: &str) {
                route.prefix(prefix).group(|route| {
                    route.get("/users", show);
                });
                route.prefix(prefix).group(|route| {
                    route.get("/users", show);
                });
            }
            "#,
        );

        assert!(
            !findings
                .iter()
                .any(|finding| finding.rule == "duplicate-route")
        );
    }

    #[test]
    fn a_view_route_inside_a_group_is_scoped() {
        let findings = findings(
            r#"
            async fn show() {}
            fn routes(route: &mut Router) {
                route.prefix("/pages").group(|route| {
                    route.view("/about", "about");
                });
                route.get("/pages/about", show);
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
    fn parameter_names_do_not_make_a_route_unique() {
        let findings = findings(
            r#"
            async fn show() {}
            fn routes(route: &mut Router) {
                route.get("/users/{user}", show);
                route.get("/users/{id}", show);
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
    fn a_parameter_route_is_not_the_bare_path() {
        let findings = findings(
            r#"
            async fn index() {}
            async fn show() {}
            fn routes(route: &mut Router) {
                route.get("/users", index);
                route.get("/users/{user}", show);
            }
            "#,
        );

        assert!(
            !findings
                .iter()
                .any(|finding| finding.rule == "duplicate-route")
        );
    }

    #[test]
    fn any_conflicts_with_a_specific_method() {
        let findings = findings(
            r#"
            async fn handle() {}
            fn routes(route: &mut Router) {
                route.any("/status", handle);
                route.get("/status", handle);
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
    fn an_inline_route_handler_is_a_route_without_a_path() {
        let findings = findings(
            r#"
            async fn handler() {}
            fn routes(route: &mut Router) {
                route.get("/status", || async { "ok" });
                route.get("/status", handler);
            }
            "#,
        );

        assert!(
            findings
                .iter()
                .any(|finding| finding.rule == "duplicate-route")
        );
        assert!(
            !findings
                .iter()
                .any(|finding| finding.rule == "route-handler")
        );
    }

    #[test]
    fn a_crate_qualified_handler_resolves() {
        let findings = findings(
            r#"
            mod http {
                pub mod handlers {
                    pub mod users {
                        pub async fn show() {}
                    }
                }
            }

            fn routes(route: &mut Router) {
                route.get("/users", crate::http::handlers::users::show);
            }
            "#,
        );

        assert!(
            !findings
                .iter()
                .any(|finding| finding.rule == "route-handler")
        );
    }

    #[test]
    fn two_commands_with_the_same_name_are_a_finding() {
        let findings = findings(
            r#"
            #[command("posts:publish")]
            async fn publish_one() {}

            #[command("posts:publish")]
            async fn publish_two() {}
            "#,
        );

        assert!(
            findings
                .iter()
                .any(|finding| finding.rule == "duplicate-command")
        );
    }

    #[test]
    fn distinct_commands_are_not_a_finding() {
        let findings = findings(
            r#"
            #[command("posts:publish")]
            async fn publish() {}

            #[command("posts:prune")]
            async fn prune() {}
            "#,
        );

        assert!(
            !findings
                .iter()
                .any(|finding| finding.rule == "duplicate-command")
        );
    }

    #[test]
    fn a_view_route_collides_with_a_get_route() {
        let findings = findings(
            r#"
            async fn show() {}
            fn routes(route: &mut Router) {
                route.get("/about", show);
                route.view("/about", "about");
            }
            "#,
        );

        assert!(
            findings
                .iter()
                .any(|finding| finding.rule == "duplicate-route")
        );
        assert!(
            !findings
                .iter()
                .any(|finding| finding.rule == "route-handler")
        );
    }

    #[test]
    fn view_and_inertia_routes_have_no_handler_to_resolve() {
        let findings = findings(
            r#"
            fn routes(route: &mut Router) {
                route.view("/about", "about");
                route.inertia("/pricing", "Pricing");
            }
            "#,
        );

        assert!(
            !findings
                .iter()
                .any(|finding| finding.rule == "route-handler")
        );
        assert!(
            !findings
                .iter()
                .any(|finding| finding.rule == "unregistered-handler")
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
    fn a_public_crud_handler_must_be_registered() {
        let findings = findings(
            r#"
            mod http {
                pub mod handlers {
                    pub mod posts {
                        pub async fn show() {}
                        pub async fn create() {}
                    }
                }
            }

            fn routes(route: &mut Router) {
                route.get("/posts", posts::show);
            }
            "#,
        );

        assert!(
            findings
                .iter()
                .any(|finding| finding.rule == "unregistered-handler"
                    && finding.message.contains("create"))
        );
        assert!(
            !findings
                .iter()
                .any(|finding| finding.message.contains("posts::show"))
        );
        assert!(
            !findings
                .iter()
                .any(|finding| finding.rule == "route-handler")
        );
    }

    #[test]
    fn a_resource_registers_the_standard_actions() {
        let findings = findings(
            r#"
            mod http {
                pub mod handlers {
                    pub mod posts {
                        pub async fn create() {}
                    }
                }
            }

            fn routes(_route: &mut Router) {
                resource!(posts);
            }
            "#,
        );

        assert!(
            !findings
                .iter()
                .any(|finding| finding.rule == "unregistered-handler")
        );
    }

    fn laravel_fixture(ignore: Option<&[&str]>) -> tempfile::TempDir {
        let directory = tempdir().expect("tempdir");
        let root = directory.path();
        fs::create_dir_all(root.join("src")).expect("src");
        fs::create_dir_all(root.join("resources/views")).expect("views");
        fs::write(
            root.join("src/lib.rs"),
            "pub fn helper() { view(\"missing\", ()); }\n",
        )
        .expect("source");
        fs::write(root.join("resources/views/other.html"), "").expect("view");

        let ignore = ignore
            .map(|rules| {
                let rules = rules
                    .iter()
                    .map(|rule| format!("\"{rule}\""))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("\n[package.metadata.crucible.laravel]\nignore = [{rules}]\n")
            })
            .unwrap_or_default();

        fs::write(
            root.join("Cargo.toml"),
            format!(
                r#"[package]
name = "fixture"
version = "0.1.0"
edition = "2024"

[dependencies]
laravel-rust = "0.2"
{ignore}"#
            ),
        )
        .expect("manifest");

        directory
    }

    #[test]
    fn the_ignore_setting_must_be_an_array_of_strings() {
        let mut rules = BTreeSet::new();
        let not_an_array = serde_json::json!({
            "crucible": { "laravel": { "ignore": "view-missing" } }
        });
        assert!(collect_ignored(&not_an_array, &mut rules).is_err());

        let not_a_string = serde_json::json!({
            "crucible": { "laravel": { "ignore": ["view-missing", 1] } }
        });
        assert!(collect_ignored(&not_a_string, &mut rules).is_err());
    }

    #[test]
    fn an_ignored_rule_is_not_a_finding() {
        let directory = laravel_fixture(Some(&["view-missing"]));
        let analysis = analyze(directory.path()).expect("analysis");

        assert!(analysis.findings.is_empty(), "{:?}", analysis.findings);
        assert_eq!(1, analysis.ignored);
    }

    #[test]
    fn a_finding_without_an_ignore_is_reported() {
        let directory = laravel_fixture(None);
        let analysis = analyze(directory.path()).expect("analysis");

        assert_eq!(1, analysis.findings.len());
        assert_eq!("view-missing", analysis.findings[0].rule);
        assert_eq!(0, analysis.ignored);
    }

    #[test]
    fn an_unknown_ignored_rule_is_an_error() {
        let directory = laravel_fixture(Some(&["view-mising"]));
        let error = analyze(directory.path())
            .expect_err("unknown rule")
            .to_string();

        assert!(error.contains("unknown Laravel rule `view-mising`"));
    }

    fn indexed(files: &[(&str, &str, &[&str])]) -> Vec<Finding> {
        let mut index = Index::default();
        for (source, path, module) in files {
            let parsed = syn::parse_file(source).expect("fixture parses");
            let module = module
                .iter()
                .map(|part| (*part).to_string())
                .collect::<Vec<_>>();
            index.collect(&parsed, Path::new(path), &module);
        }
        index.check()
    }

    #[test]
    fn a_route_file_registered_on_the_application_is_not_a_finding() {
        let findings = indexed(&[
            (
                "pub fn configure(app: &mut Application) { app.routes(web::routes); }",
                "src/app.rs",
                &["app"],
            ),
            (
                "pub fn routes(route: &mut Router) { route.get(\"/users\", users::show); }",
                "src/routes/web.rs",
                &["routes", "web"],
            ),
            (
                "pub async fn show() {}",
                "src/http/handlers/users.rs",
                &["http", "handlers", "users"],
            ),
        ]);

        assert!(
            !findings
                .iter()
                .any(|finding| finding.rule == "unregistered-route-file")
        );
    }

    #[test]
    fn a_route_file_registered_with_web_or_api_is_not_a_finding() {
        let findings = indexed(&[
            (
                "pub fn configure(routing: &mut Routing) { routing.web(web::routes).api(api::routes); }",
                "src/app.rs",
                &["app"],
            ),
            (
                "pub fn routes(route: &mut Router) { route.get(\"/a\", handlers::show); }",
                "src/routes/web.rs",
                &["routes", "web"],
            ),
            (
                "pub fn routes(route: &mut Router) { route.get(\"/b\", handlers::show); }",
                "src/routes/api.rs",
                &["routes", "api"],
            ),
            (
                "pub async fn show() {}",
                "src/http/handlers/mod.rs",
                &["http", "handlers"],
            ),
        ]);

        assert!(
            !findings
                .iter()
                .any(|finding| finding.rule == "unregistered-route-file")
        );
    }

    #[test]
    fn a_route_file_no_application_registers_is_a_finding() {
        let findings = indexed(&[
            (
                "pub fn configure(_app: &mut Application) {}",
                "src/app.rs",
                &["app"],
            ),
            (
                "pub fn routes(route: &mut Router) { route.get(\"/users\", users::show); }",
                "src/routes/web.rs",
                &["routes", "web"],
            ),
            (
                "pub async fn show() {}",
                "src/http/handlers/users.rs",
                &["http", "handlers", "users"],
            ),
        ]);

        assert!(findings.iter().any(|finding| {
            finding.rule == "unregistered-route-file" && finding.message.contains("routes::web")
        }));
    }

    #[test]
    fn a_view_name_must_have_a_file_under_resources_views() {
        let directory = tempdir().expect("tempdir");
        let root = directory.path();
        fs::create_dir_all(root.join("resources/views/admin")).expect("views");
        fs::write(root.join("resources/views/admin/profile.html"), "").expect("view");

        let views = vec![
            ViewRef {
                name: "admin.profile".to_string(),
                file: PathBuf::from("src/http/handlers/admin.rs"),
                line: 1,
            },
            ViewRef {
                name: "admin.missing".to_string(),
                file: PathBuf::from("src/http/handlers/admin.rs"),
                line: 2,
            },
            ViewRef {
                name: "billing::invoice".to_string(),
                file: PathBuf::from("src/http/handlers/admin.rs"),
                line: 3,
            },
        ];

        let findings = missing_views(root, &views).expect("views");
        assert_eq!(1, findings.len());
        assert_eq!("view-missing", findings[0].rule);
        assert_eq!(2, findings[0].line);
        assert!(findings[0].message.contains("admin.missing"));
    }

    #[test]
    fn view_calls_are_collected_from_code() {
        let parsed = syn::parse_file(
            r#"
            fn handler() {
                let _page = view("posts.show", ());
                let _static = route.view("/about", "about");
                let _dynamic = view(name);
            }
            "#,
        )
        .expect("fixture parses");

        let mut index = Index::default();
        index.collect(&parsed, Path::new("src/http/handlers/posts.rs"), &[]);

        let names = index
            .views
            .iter()
            .map(|view| view.name.as_str())
            .collect::<Vec<_>>();
        assert_eq!(vec!["posts.show", "about"], names);
    }

    #[test]
    fn template_targets_reads_includes_and_extends() {
        let targets = template_targets(
            "{% extends \"layouts.app\" %}\n\
             {% include 'partials.nav' %}\n\
             {% import \"components\" as ui %}\n\
             {% from \"components.button\" import button %}\n\
             {% include \"partials.promo\" ignore missing %}\n\
             {% include template %}",
        );

        assert_eq!(
            vec![
                ("layouts.app".to_string(), 1),
                ("partials.nav".to_string(), 2),
                ("components".to_string(), 3),
                ("components.button".to_string(), 4),
            ],
            targets
        );
    }

    #[test]
    fn template_comments_and_raw_blocks_are_skipped() {
        let targets = template_targets(
            "{# {% include \"old.missing\" %} #}\n\
             {% raw %}{% include \"example.missing\" %}{% endraw %}\n\
             {% include \"real.missing\" %}",
        );

        assert_eq!(vec![("real.missing".to_string(), 3)], targets);
    }

    #[test]
    fn a_template_target_must_have_a_file_under_resources_views() {
        let directory = tempdir().expect("tempdir");
        let root = directory.path();
        fs::create_dir_all(root.join("resources/views/layouts")).expect("layouts");
        fs::create_dir_all(root.join("resources/views/partials")).expect("partials");
        fs::write(root.join("resources/views/layouts/app.html"), "").expect("layout");
        fs::write(root.join("resources/views/partials/nav.html"), "").expect("nav");
        fs::write(
            root.join("resources/views/page.html"),
            "{% extends \"layouts.app\" %}\n\
             {% include \"partials.nav\" %}\n\
             {% include \"partials.missing\" %}\n\
             {% include \"partials.promo\" ignore missing %}\n\
             {% include \"layouts/app.html\" %}",
        )
        .expect("page");

        let findings = template_target_findings(root).expect("targets");
        assert_eq!(1, findings.len());
        assert_eq!("template-target", findings[0].rule);
        assert_eq!(3, findings[0].line);
        assert!(findings[0].message.contains("partials.missing"));
    }

    #[test]
    fn route_names_reads_template_calls() {
        assert_eq!(
            vec!["posts::show".to_string()],
            route_names("{{ route(\"posts::show\") }}")
        );
    }

    #[test]
    fn a_template_route_name_must_resolve() {
        let directory = tempdir().expect("tempdir");
        let root = directory.path();
        fs::create_dir_all(root.join("resources/views")).expect("views");
        fs::write(
            root.join("resources/views/page.html"),
            "{{ route(\"posts::show\") }}\n{{ route(\"posts::missing\") }}\n",
        )
        .expect("template");

        let functions = vec![Function {
            name: "show".to_string(),
            module: vec![
                "http".to_string(),
                "handlers".to_string(),
                "posts".to_string(),
            ],
            public: true,
            file: PathBuf::from("src/http/handlers/posts.rs"),
            line: 1,
        }];

        let findings = template_route_findings(root, &functions).expect("template routes");
        assert_eq!(1, findings.len());
        assert_eq!("template-route", findings[0].rule);
        assert_eq!(2, findings[0].line);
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
