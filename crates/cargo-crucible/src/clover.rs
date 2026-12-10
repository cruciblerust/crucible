//! Clover and OpenClover documents (D-039): llvm-cov's line hits, the method
//! structure read with `syn`, in PHP Crucible's document shape.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use syn::visit::{self, Visit};

/// A path as components compare it: without Windows' verbatim prefix and with
/// one separator, so `\\?\C:\a/b` and `C:\a\b` are the same path.
fn comparable(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        let text = match text.strip_prefix(r"\\?\UNC\") {
            Some(rest) => format!(r"\\{rest}"),
            None => text
                .strip_prefix(r"\\?\")
                .unwrap_or(text.as_ref())
                .to_string(),
        };
        PathBuf::from(text.replace('/', "\\"))
    }
    #[cfg(not(windows))]
    {
        path.to_path_buf()
    }
}

/// One source file to report: its llvm-cov lines and branches, and its text.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceFile {
    pub path: String,
    pub package: String,
    pub source: String,
    /// Line number to hits, one entry per `DA` record.
    pub lines: BTreeMap<u64, u64>,
    /// `BRDA` records: (total, covered).
    pub branches: (u64, u64),
}

/// A `fn` item: its path inside the file, span, complexity and visibility.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Method {
    pub name: String,
    pub start: u64,
    pub end: u64,
    pub complexity: u64,
    pub visibility: &'static str,
    pub is_static: bool,
}

/// The files of an LCOV document under `root`, each with its text and the
/// package whose directory holds it: the deepest of `packages` (D-039).
pub fn from_lcov(lcov: &str, root: &Path, packages: &[(PathBuf, String)]) -> Vec<SourceFile> {
    let mut files = Vec::new();
    let mut current: Option<SourceFile> = None;
    let root = comparable(root);
    let packages = packages
        .iter()
        .map(|(directory, name)| (comparable(directory), name.clone()))
        .collect::<Vec<_>>();

    for line in lcov.lines() {
        if let Some(path) = line.strip_prefix("SF:") {
            let file = comparable(Path::new(path));
            current = file.starts_with(&root).then(|| {
                let package = packages
                    .iter()
                    .filter(|(directory, _)| file.starts_with(directory))
                    .max_by_key(|(directory, _)| directory.components().count())
                    .map(|(_, name)| name.clone())
                    .unwrap_or_default();
                SourceFile {
                    path: path.to_string(),
                    package,
                    source: std::fs::read_to_string(&file).unwrap_or_default(),
                    lines: BTreeMap::new(),
                    branches: (0, 0),
                }
            });
        } else if line == "end_of_record" {
            files.extend(current.take());
        } else if let Some(file) = current.as_mut() {
            if let Some((number, hits)) = line
                .strip_prefix("DA:")
                .and_then(|record| record.split_once(','))
                && let (Ok(number), Ok(hits)) =
                    (number.parse(), hits.split(',').next().unwrap_or("").parse())
            {
                file.lines.insert(number, hits);
            } else if let Some(record) = line.strip_prefix("BRDA:") {
                let taken = record.rsplit(',').next().unwrap_or("-");
                file.branches.0 += 1;
                file.branches.1 += u64::from(taken.parse::<u64>().is_ok_and(|taken| taken > 0));
            }
        }
    }

    files.sort_by_cached_key(|file| comparable(Path::new(&file.path)));
    files
}

/// Every `fn` item of the source, in source order.
pub fn methods(source: &str) -> Vec<Method> {
    let Ok(file) = syn::parse_file(source) else {
        return Vec::new();
    };
    let mut finder = Finder::default();
    finder.visit_file(&file);
    finder.methods.sort_by_key(|method| method.start);
    finder.methods
}

#[derive(Default)]
struct Finder {
    path: Vec<String>,
    methods: Vec<Method>,
}

impl Finder {
    /// A method with a body: recorded, then its nested items under its name.
    fn method(&mut self, sig: &syn::Signature, block: &syn::Block, visibility: &'static str) {
        self.push(&sig.ident, sig, block, visibility, sig.receiver().is_none());
        self.within(sig.ident.to_string(), |finder| {
            visit::visit_block(finder, block)
        });
    }

    fn push(
        &mut self,
        ident: &syn::Ident,
        sig: &syn::Signature,
        block: &syn::Block,
        visibility: &'static str,
        is_static: bool,
    ) {
        let mut name = self.path.clone();
        name.push(ident.to_string());
        let mut complexity = Complexity { points: 1 };
        complexity.visit_block(block);

        self.methods.push(Method {
            name: name.join("::"),
            start: sig.fn_token.span.start().line as u64,
            end: block.brace_token.span.close().start().line as u64,
            complexity: complexity.points,
            visibility,
            is_static,
        });
    }

    fn within(&mut self, segment: String, walk: impl FnOnce(&mut Self)) {
        self.path.push(segment);
        walk(self);
        self.path.pop();
    }
}

fn visibility(vis: &syn::Visibility) -> &'static str {
    match vis {
        syn::Visibility::Public(_) => "public",
        syn::Visibility::Restricted(_) => "package",
        syn::Visibility::Inherited => "private",
    }
}

/// The last path segment of an `impl`'s type: `Counter` for `impl Counter`,
/// through references and groups; `impl` for a type with no name of its own.
/// Path coverage names its functions the same way (D-060).
pub(crate) fn type_name(ty: &syn::Type) -> String {
    match ty {
        syn::Type::Path(path) => path
            .path
            .segments
            .last()
            .map(|segment| segment.ident.to_string())
            .unwrap_or_default(),
        syn::Type::Reference(reference) => type_name(&reference.elem),
        syn::Type::Paren(paren) => type_name(&paren.elem),
        syn::Type::Group(group) => type_name(&group.elem),
        _ => "impl".to_string(),
    }
}

impl<'ast> Visit<'ast> for Finder {
    fn visit_item_fn(&mut self, node: &'ast syn::ItemFn) {
        self.push(
            &node.sig.ident,
            &node.sig,
            &node.block,
            visibility(&node.vis),
            false,
        );
        // A fn written inside a fn is a method of its own.
        let name = node.sig.ident.to_string();
        self.within(name, |finder| visit::visit_block(finder, &node.block));
    }

    fn visit_item_mod(&mut self, node: &'ast syn::ItemMod) {
        self.within(node.ident.to_string(), |finder| {
            visit::visit_item_mod(finder, node)
        });
    }

    fn visit_item_impl(&mut self, node: &'ast syn::ItemImpl) {
        self.within(type_name(&node.self_ty), |finder| {
            for item in &node.items {
                match item {
                    syn::ImplItem::Fn(function) => {
                        finder.method(&function.sig, &function.block, visibility(&function.vis));
                    }
                    other => visit::visit_impl_item(finder, other),
                }
            }
        });
    }

    fn visit_item_trait(&mut self, node: &'ast syn::ItemTrait) {
        self.within(node.ident.to_string(), |finder| {
            for item in &node.items {
                if let syn::TraitItem::Fn(function) = item
                    && let Some(block) = &function.default
                {
                    finder.method(&function.sig, block, "public");
                }
            }
        });
    }
}

/// PHP's decision points mapped to Rust (D-039); a nested item is its own method.
struct Complexity {
    points: u64,
}

impl<'ast> Visit<'ast> for Complexity {
    fn visit_item(&mut self, _: &'ast syn::Item) {}

    fn visit_expr_if(&mut self, node: &'ast syn::ExprIf) {
        self.points += 1;
        visit::visit_expr_if(self, node);
    }

    fn visit_expr_while(&mut self, node: &'ast syn::ExprWhile) {
        self.points += 1;
        visit::visit_expr_while(self, node);
    }

    fn visit_expr_for_loop(&mut self, node: &'ast syn::ExprForLoop) {
        self.points += 1;
        visit::visit_expr_for_loop(self, node);
    }

    fn visit_expr_try(&mut self, node: &'ast syn::ExprTry) {
        self.points += 1;
        visit::visit_expr_try(self, node);
    }

    fn visit_expr_binary(&mut self, node: &'ast syn::ExprBinary) {
        if matches!(node.op, syn::BinOp::And(_) | syn::BinOp::Or(_)) {
            self.points += 1;
        }
        visit::visit_expr_binary(self, node);
    }

    fn visit_expr_match(&mut self, node: &'ast syn::ExprMatch) {
        self.points += node.arms.len().saturating_sub(1) as u64;
        self.points += node.arms.iter().filter(|arm| arm.guard.is_some()).count() as u64;
        visit::visit_expr_match(self, node);
    }
}

/// The file's lines and the lines holding only a comment: (loc, comment lines).
/// A line is code when a token starts on it or a multi-line token spans it; a
/// doc comment lexes as an attribute but is a comment (D-039).
pub fn line_counts(source: &str) -> (u64, u64) {
    let text: Vec<&str> = source.lines().collect();
    let loc = text.len() as u64;
    let Ok(tokens) = source.parse::<proc_macro2::TokenStream>() else {
        return (loc, 0);
    };

    let mut code = std::collections::BTreeSet::new();
    mark(tokens, &text, &mut code);

    let comments = text
        .iter()
        .enumerate()
        .filter(|(index, line)| !line.trim().is_empty() && !code.contains(&(index + 1)))
        .count() as u64;

    (loc, comments)
}

/// Whether the source text at a span's start is a comment: a doc comment's tokens.
fn is_comment(text: &[&str], span: proc_macro2::Span) -> bool {
    let start = span.start();
    text.get(start.line.wrapping_sub(1))
        .map(|line| line.chars().skip(start.column).collect::<String>())
        .is_some_and(|rest| rest.starts_with("//") || rest.starts_with("/*"))
}

fn mark(
    tokens: proc_macro2::TokenStream,
    text: &[&str],
    code: &mut std::collections::BTreeSet<usize>,
) {
    for token in tokens {
        let span = token.span();
        if is_comment(text, span) {
            continue;
        }

        match token {
            proc_macro2::TokenTree::Group(group) => {
                code.insert(group.span_open().start().line);
                code.insert(group.span_close().start().line);
                mark(group.stream(), text, code);
            }
            _ => {
                code.extend(span.start().line..=span.end().line);
            }
        }
    }
}

/// PHP's CRAP curve on a method's line coverage, in percent.
pub fn crap(complexity: u64, coverage: f64) -> f64 {
    let c = complexity as f64;
    if coverage == 0.0 {
        c * c + c
    } else if coverage >= 95.0 {
        c
    } else {
        c * c * (1.0 - coverage / 100.0).powi(3) + c
    }
}

/// The methods llvm-cov measured, each with its line coverage in percent,
/// whether a line of it ran, and whether every line of it ran: PHP counts a
/// method covered only then (D-056). A function with no measured line was not
/// compiled for this target (`#[cfg]`) and is not reported, as its lines are
/// not (D-039).
pub(crate) fn measured(source: &SourceFile) -> Vec<(Method, f64, bool, bool)> {
    methods(&source.source)
        .into_iter()
        .filter_map(|method| {
            let span: Vec<u64> = (method.start..=method.end)
                .filter_map(|line| source.lines.get(&line).copied())
                .collect();
            if span.is_empty() {
                return None;
            }
            let executed = span.iter().filter(|hits| **hits > 0).count();
            let coverage = 100.0 * executed as f64 / span.len() as f64;
            Some((method, coverage, executed > 0, executed == span.len()))
        })
        .collect()
}

/// PHP's signature: visibility unless public, `static`, the name, `()`.
fn signature(method: &Method, name: &str) -> String {
    let mut signature = String::new();
    if method.visibility != "public" {
        signature.push_str(method.visibility);
        signature.push(' ');
    }
    if method.is_static {
        signature.push_str("static ");
    }
    signature.push_str(name);
    signature.push_str("()");
    signature
}

type Counts = BTreeMap<&'static str, u64>;

const CLOVER_FILE: &[&str] = &[
    "loc",
    "ncloc",
    "classes",
    "methods",
    "coveredmethods",
    "conditionals",
    "coveredconditionals",
    "statements",
    "coveredstatements",
    "elements",
    "coveredelements",
];
const OPEN_FILE: &[&str] = &[
    "loc",
    "ncloc",
    "classes",
    "complexity",
    "elements",
    "coveredelements",
    "conditionals",
    "coveredconditionals",
    "statements",
    "coveredstatements",
    "methods",
    "coveredmethods",
];
const OPEN_PACKAGE: &[&str] = &[
    "complexity",
    "elements",
    "coveredelements",
    "conditionals",
    "coveredconditionals",
    "statements",
    "coveredstatements",
    "methods",
    "coveredmethods",
];

fn metrics(counts: &Counts, keys: &[&str]) -> String {
    let attributes: String = keys
        .iter()
        .map(|key| format!(" {key}=\"{}\"", counts.get(key).copied().unwrap_or(0)))
        .collect();
    format!("<metrics{attributes}/>")
}

pub(crate) fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn add(into: &mut Counts, from: &Counts) {
    for (key, value) in from {
        *into.entry(key).or_default() += value;
    }
}

/// One file's body and counts.
fn file(source: &SourceFile, open: bool) -> (String, Counts) {
    let (loc, comments) = line_counts(&source.source);
    let mut counts = Counts::new();
    counts.insert("loc", loc);
    counts.insert("ncloc", loc - comments);
    counts.insert("classes", 0);

    let mut method_rows = BTreeMap::new();

    for (method, coverage, ran, whole) in measured(source) {
        // The row's count says whether the method was entered; the metric
        // counts it covered only when all of it ran (D-056).
        let count = u64::from(ran);

        *counts.entry("complexity").or_default() += method.complexity;
        *counts.entry("methods").or_default() += 1;
        *counts.entry("coveredmethods").or_default() += u64::from(whole);

        let row = if open {
            let signature = signature(&method, &method.name);
            format!(
                "        <line num=\"{}\" type=\"method\" complexity=\"{}\" count=\"{count}\" signature=\"{}\" visibility=\"{}\"/>\n",
                method.start,
                method.complexity,
                escape(&signature),
                method.visibility,
            )
        } else {
            format!(
                "        <line num=\"{}\" type=\"method\" name=\"{}\" visibility=\"{}\" complexity=\"{}\" crap=\"{}\" count=\"{count}\"/>\n",
                method.start,
                escape(&method.name),
                method.visibility,
                method.complexity,
                report_number(crap(method.complexity, coverage)),
            )
        };
        method_rows.entry(method.start).or_insert(row);
    }

    let mut rows = String::new();
    for (line, hits) in &source.lines {
        if method_rows.contains_key(line) {
            continue;
        }
        *counts.entry("statements").or_default() += 1;
        *counts.entry("coveredstatements").or_default() += u64::from(*hits > 0);
        rows.push_str(&format!(
            "        <line num=\"{line}\" type=\"stmt\" count=\"{hits}\"/>\n"
        ));
    }

    let (branches, covered_branches) = source.branches;
    let get = |counts: &Counts, key| counts.get(key).copied().unwrap_or(0);
    counts.insert("conditionals", branches);
    counts.insert("coveredconditionals", covered_branches);
    counts.insert(
        "elements",
        get(&counts, "statements") + get(&counts, "methods") + branches,
    );
    counts.insert(
        "coveredelements",
        get(&counts, "coveredstatements") + get(&counts, "coveredmethods") + covered_branches,
    );

    let methods: String = method_rows.into_values().collect();
    let body = if open {
        let name = std::path::Path::new(&source.path)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        format!(
            "      <file name=\"{}\" path=\"{}\">\n        {}\n{methods}{rows}      </file>\n",
            escape(&name),
            escape(&source.path),
            metrics(&counts, OPEN_FILE),
        )
    } else {
        format!(
            "      <file name=\"{}\">\n{methods}{rows}        {}\n      </file>\n",
            escape(&source.path),
            metrics(&counts, CLOVER_FILE),
        )
    };

    (body, counts)
}

/// The Clover document, or OpenClover's framing of it.
pub fn write(files: &[SourceFile], timestamp: u64, open: bool) -> String {
    let mut sorted: Vec<&SourceFile> = files.iter().collect();
    sorted.sort_by(|a, b| a.path.cmp(&b.path));

    let mut packages: Vec<(String, String, Counts)> = Vec::new();
    let mut totals = Counts::new();

    for source in sorted {
        let (body, counts) = file(source, open);
        add(&mut totals, &counts);
        *totals.entry("files").or_default() += 1;

        match packages
            .iter_mut()
            .find(|(name, ..)| *name == source.package)
        {
            Some((_, bodies, package)) => {
                bodies.push_str(&body);
                add(package, &counts);
            }
            None => packages.push((source.package.clone(), body, counts)),
        }
    }

    let rendered: String = packages
        .iter()
        .map(|(name, bodies, counts)| {
            if open {
                format!(
                    "    <package name=\"{}\">\n      {}\n{bodies}    </package>\n",
                    escape(name),
                    metrics(counts, OPEN_PACKAGE),
                )
            } else {
                format!(
                    "    <package name=\"{}\">\n{bodies}    </package>\n",
                    escape(name)
                )
            }
        })
        .collect();

    if open {
        let mut keys = vec!["files"];
        keys.extend_from_slice(OPEN_FILE);
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<coverage clover=\"3.2.0\" generated=\"{timestamp}\">\n  <project timestamp=\"{timestamp}\" name=\"OpenClover Coverage\">\n    {}\n{rendered}  </project>\n</coverage>\n",
            metrics(&totals, &keys),
        )
    } else {
        let mut keys = vec!["files"];
        keys.extend_from_slice(CLOVER_FILE);
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<coverage generated=\"{timestamp}\">\n  <project timestamp=\"{timestamp}\" name=\"Clover Coverage\">\n{rendered}    {}\n  </project>\n</coverage>\n",
            metrics(&totals, &keys),
        )
    }
}

/// PHP Crucible's Crap4J document over the same methods (D-040). Its
/// `<project/>` is empty, as PHP's is (D-056).
pub fn write_crap4j(files: &[SourceFile], timestamp: u64) -> String {
    const THRESHOLD: f64 = 30.0;
    let mut sorted: Vec<&SourceFile> = files.iter().collect();
    sorted.sort_by(|a, b| a.path.cmp(&b.path));

    let (mut count, mut crappy, mut total_crap, mut total_load) = (0u64, 0u64, 0.0, 0.0);
    let mut rows = String::new();

    for source in sorted {
        for (method, coverage, ..) in measured(source) {
            let crap = crap(method.complexity, coverage);
            let complexity = method.complexity as f64;
            let load = if crap >= THRESHOLD {
                crappy += 1;
                complexity * (1.0 - coverage / 100.0) + complexity / THRESHOLD
            } else {
                0.0
            };
            count += 1;
            total_crap += crap;
            total_load += load;

            let (class, name) = method
                .name
                .rsplit_once("::")
                .unwrap_or(("", method.name.as_str()));
            let signature = escape(&signature(&method, name));
            rows.push_str(&format!(
                "      <method>\n        <package>{}</package>\n        <className>{}</className>\n        <methodName>{}</methodName>\n        <methodSignature>{signature}</methodSignature>\n        <fullMethod>{signature}</fullMethod>\n        <crap>{}</crap>\n        <complexity>{}</complexity>\n        <coverage>{}</coverage>\n        <crapLoad>{}</crapLoad>\n      </method>\n",
                escape(&source.package),
                escape(class),
                escape(name),
                report_number(crap),
                method.complexity,
                report_number(coverage),
                load.round() as u64,
            ));
        }
    }

    let percent = if count == 0 {
        0.0
    } else {
        100.0 * crappy as f64 / count as f64
    };
    let (year, month, day) = crate::events::civil((timestamp / 86_400) as i64);
    let of_day = timestamp % 86_400;

    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<crap_result>\n  <project/>\n  <timestamp>{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}</timestamp>\n  <stats>\n    <name>Method Crap Stats</name>\n    <methodCount>{count}</methodCount>\n    <crapMethodCount>{crappy}</crapMethodCount>\n    <crapLoad>{}</crapLoad>\n    <totalCrap>{}</totalCrap>\n    <crapMethodPercent>{}</crapMethodPercent>\n  </stats>\n  <methods>\n{rows}  </methods>\n</crap_result>\n",
        of_day / 3600,
        of_day % 3600 / 60,
        of_day % 60,
        total_load.round() as u64,
        report_number(total_crap),
        report_number(percent),
    )
}

/// Two places, as PHP's `sprintf('%01.2F')` prints them: the binary value
/// rounded once, an exact half to the even digit. The coverage XML's totals (D-056).
pub(crate) fn two_places(value: f64) -> String {
    format!("{value:.2}")
}

/// A CRAP index or a coverage percentage as PHP's Clover, OpenClover, Crap4J
/// and coverage XML method rows print it: two places, then no trailing zero
/// and no bare point, so `1`, `50`, `37.5`, and `26.12` for 26.125 (D-056).
pub(crate) fn report_number(value: f64) -> String {
    two_places(value)
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = include_str!("../tests/fixtures/clover/lib.rs.txt");

    fn fixture() -> SourceFile {
        let lcov = include_str!("../tests/fixtures/clover/lcov.info");
        let lines = lcov
            .lines()
            .filter_map(|line| line.strip_prefix("DA:"))
            .map(|record| {
                let (line, hits) = record.split_once(',').expect("DA");
                (line.parse().expect("line"), hits.parse().expect("hits"))
            })
            .collect();

        SourceFile {
            path: "/work/clo/src/lib.rs".to_string(),
            package: "clo".to_string(),
            source: SOURCE.to_string(),
            lines,
            branches: (0, 0),
        }
    }

    fn method(
        name: &str,
        (start, end): (u64, u64),
        complexity: u64,
        visibility: &'static str,
    ) -> Method {
        Method {
            name: name.to_string(),
            start,
            end,
            complexity,
            visibility,
            is_static: false,
        }
    }

    #[test]
    fn every_fn_is_a_method_named_by_its_path_in_the_file() {
        assert_eq!(
            vec![
                method("classify", (1, 9), 3, "public"),
                method("Counter::bump", (16, 18), 1, "public"),
                method("Counter::reset", (20, 22), 1, "public"),
                method("largest", (25, 30), 3, "public"),
                method("unused_generic", (32, 34), 1, "public"),
                method("tests::classifies", (41, 44), 1, "private"),
                method("tests::bumps", (47, 52), 1, "private"),
            ],
            methods(SOURCE)
        );
    }

    #[test]
    fn complexity_counts_rusts_decision_points() {
        let source = r#"
pub(crate) fn decide(a: bool, b: bool, n: Option<u8>) -> Result<u8, ()> {
    while a && b {}
    for _ in 0..1 {}
    let value = n.ok_or(())?;
    let _ = || if a || b { 1 } else { 2 };
    Ok(match value {
        0 => 0,
        1 if a => 1,
        _ => 2,
    })
}

struct Unit;

impl Unit {
    pub(super) fn make() -> Self {
        Unit
    }
}
"#;
        // 1 + while + && + for + ? + closure's if + || + 2 more arms + guard = 10
        let found = methods(source);
        assert_eq!(10, found[0].complexity, "{found:?}");
        assert_eq!("package", found[0].visibility);
        assert!(!found[0].is_static);
        assert_eq!("Unit::make", found[1].name);
        assert_eq!("package", found[1].visibility);
        assert!(found[1].is_static);
    }

    #[test]
    fn a_comment_line_is_not_code_and_a_blank_line_is() {
        let source = "//! Crate docs.\n\n/// A doc comment.\nfn f() {\n    // inside\n    let s = \"// not a comment\";\n    /* a\n       block */\n}\n";
        // 9 lines: comments on 1, 3, 5, 7, 8; the string's `//` is code.
        assert_eq!((9, 5), line_counts(source));
        assert_eq!((53, 0), line_counts(SOURCE));
    }

    #[test]
    fn crap_is_phps_curve() {
        assert_eq!(12.0, crap(3, 0.0));
        assert_eq!(3.0, crap(3, 95.0));
        assert_eq!("3.03", format!("{:.2}", crap(3, 600.0 / 7.0)));
        assert_eq!(2.0, crap(1, 0.0));
    }

    #[test]
    fn the_clover_document_is_phps() {
        let expected = r#"<?xml version="1.0" encoding="UTF-8"?>
<coverage generated="1796724000">
  <project timestamp="1796724000" name="Clover Coverage">
    <package name="clo">
      <file name="/work/clo/src/lib.rs">
        <line num="1" type="method" name="classify" visibility="public" complexity="3" crap="3.03" count="1"/>
        <line num="16" type="method" name="Counter::bump" visibility="public" complexity="1" crap="1" count="1"/>
        <line num="20" type="method" name="Counter::reset" visibility="public" complexity="1" crap="2" count="0"/>
        <line num="25" type="method" name="largest" visibility="public" complexity="3" crap="3" count="1"/>
        <line num="32" type="method" name="unused_generic" visibility="public" complexity="1" crap="2" count="0"/>
        <line num="41" type="method" name="tests::classifies" visibility="private" complexity="1" crap="1" count="1"/>
        <line num="47" type="method" name="tests::bumps" visibility="private" complexity="1" crap="1" count="1"/>
        <line num="2" type="stmt" count="2"/>
        <line num="3" type="stmt" count="1"/>
        <line num="4" type="stmt" count="1"/>
        <line num="5" type="stmt" count="0"/>
        <line num="7" type="stmt" count="1"/>
        <line num="9" type="stmt" count="2"/>
        <line num="17" type="stmt" count="1"/>
        <line num="18" type="stmt" count="1"/>
        <line num="21" type="stmt" count="0"/>
        <line num="22" type="stmt" count="0"/>
        <line num="26" type="stmt" count="3"/>
        <line num="27" type="stmt" count="2"/>
        <line num="28" type="stmt" count="2"/>
        <line num="29" type="stmt" count="3"/>
        <line num="30" type="stmt" count="1"/>
        <line num="33" type="stmt" count="0"/>
        <line num="34" type="stmt" count="0"/>
        <line num="42" type="stmt" count="1"/>
        <line num="43" type="stmt" count="1"/>
        <line num="44" type="stmt" count="1"/>
        <line num="48" type="stmt" count="1"/>
        <line num="49" type="stmt" count="1"/>
        <line num="50" type="stmt" count="1"/>
        <line num="51" type="stmt" count="1"/>
        <line num="52" type="stmt" count="1"/>
        <metrics loc="53" ncloc="53" classes="0" methods="7" coveredmethods="4" conditionals="0" coveredconditionals="0" statements="25" coveredstatements="20" elements="32" coveredelements="24"/>
      </file>
    </package>
    <metrics files="1" loc="53" ncloc="53" classes="0" methods="7" coveredmethods="4" conditionals="0" coveredconditionals="0" statements="25" coveredstatements="20" elements="32" coveredelements="24"/>
  </project>
</coverage>
"#;
        assert_eq!(expected, write(&[fixture()], 1_796_724_000, false));
    }

    #[test]
    fn the_openclover_document_is_phps_framing() {
        let document = write(&[fixture()], 1_796_724_000, true);
        let head = r#"<?xml version="1.0" encoding="UTF-8"?>
<coverage clover="3.2.0" generated="1796724000">
  <project timestamp="1796724000" name="OpenClover Coverage">
    <metrics files="1" loc="53" ncloc="53" classes="0" complexity="11" elements="32" coveredelements="24" conditionals="0" coveredconditionals="0" statements="25" coveredstatements="20" methods="7" coveredmethods="4"/>
    <package name="clo">
      <metrics complexity="11" elements="32" coveredelements="24" conditionals="0" coveredconditionals="0" statements="25" coveredstatements="20" methods="7" coveredmethods="4"/>
      <file name="lib.rs" path="/work/clo/src/lib.rs">
        <metrics loc="53" ncloc="53" classes="0" complexity="11" elements="32" coveredelements="24" conditionals="0" coveredconditionals="0" statements="25" coveredstatements="20" methods="7" coveredmethods="4"/>
        <line num="1" type="method" complexity="3" count="1" signature="classify()" visibility="public"/>
"#;
        assert!(document.starts_with(head), "{document}");
        assert!(document.contains(
            r#"<line num="41" type="method" complexity="1" count="1" signature="private tests::classifies()" visibility="private"/>"#
        ));
        assert!(document.ends_with("      </file>\n    </package>\n  </project>\n</coverage>\n"));
    }

    #[test]
    fn lcov_files_outside_the_root_are_not_reported() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = directory.path().canonicalize().expect("root");
        let member = root.join("crates/member");
        std::fs::create_dir_all(member.join("src")).expect("src");
        std::fs::create_dir_all(root.join("src")).expect("src");
        std::fs::write(member.join("src/lib.rs"), "pub fn f() {}\n").expect("member");
        std::fs::write(root.join("src/main.rs"), "fn main() {}\n").expect("main");

        let lcov = format!(
            "SF:{member}/src/lib.rs\nFN:1,_RNv\nDA:1,3\nBRDA:1,0,0,2\nBRDA:1,0,1,0\nBRDA:1,0,2,-\nend_of_record\n\
             SF:/rustc/abc/library/core/src/option.rs\nDA:10,1\nend_of_record\n\
             SF:{root}/src/main.rs\nDA:1,0\nend_of_record\n",
            member = member.display(),
            root = root.display(),
        );
        let packages = vec![
            (root.clone(), "top".to_string()),
            (member.clone(), "member".to_string()),
        ];

        let files = from_lcov(&lcov, &root, &packages);

        assert_eq!(2, files.len(), "{files:?}");
        assert_eq!(format!("{}/src/lib.rs", member.display()), files[0].path);
        assert_eq!("member", files[0].package);
        assert_eq!("pub fn f() {}\n", files[0].source);
        assert_eq!(BTreeMap::from([(1, 3)]), files[0].lines);
        assert_eq!((3, 1), files[0].branches);
        assert_eq!("top", files[1].package);
        assert_eq!(BTreeMap::from([(1, 0)]), files[1].lines);
    }

    #[cfg(windows)]
    #[test]
    fn verbatim_and_mixed_separators_are_one_path() {
        assert_eq!(
            comparable(Path::new(r"\\?\C:\a/b")),
            PathBuf::from(r"C:\a\b")
        );
        assert_eq!(
            comparable(Path::new(r"\\?\UNC\srv\share/x")),
            PathBuf::from(r"\\srv\share\x")
        );
    }

    /// `/work/lib.rs` of package `work`, with llvm-cov's hits per line and no branches.
    fn work_file(source: &str, lines: impl IntoIterator<Item = (u64, u64)>) -> SourceFile {
        SourceFile {
            path: "/work/lib.rs".to_string(),
            package: "work".to_string(),
            source: source.to_string(),
            lines: lines.into_iter().collect(),
            branches: (0, 0),
        }
    }

    #[test]
    fn a_function_llvm_cov_did_not_measure_is_not_reported() {
        // Compiled out on this target: llvm-cov has no line for it.
        let source = "pub fn here() {\n    work();\n}\n\n#[cfg(windows)]\npub fn there() {\n    work();\n}\n";
        let file = work_file(source, [(1, 1), (2, 1), (3, 1)]);

        let document = write(&[file], 0, false);

        assert!(!document.contains("there"), "{document}");
        assert!(
            document.contains(r#"methods="1" coveredmethods="1""#),
            "{document}"
        );
        assert!(
            document.contains(r#"elements="3" coveredelements="3""#),
            "{document}"
        );
    }

    #[test]
    fn the_crap4j_document_is_phps() {
        let method = |package: &str,
                      class: &str,
                      name: &str,
                      signature: &str,
                      crap: &str,
                      complexity: u64,
                      coverage: &str| {
            format!(
                "      <method>\n        <package>{package}</package>\n        <className>{class}</className>\n        <methodName>{name}</methodName>\n        <methodSignature>{signature}</methodSignature>\n        <fullMethod>{signature}</fullMethod>\n        <crap>{crap}</crap>\n        <complexity>{complexity}</complexity>\n        <coverage>{coverage}</coverage>\n        <crapLoad>0</crapLoad>\n      </method>\n"
            )
        };
        let methods = [
            method("clo", "", "classify", "classify()", "3.03", 3, "85.71"),
            method("clo", "Counter", "bump", "bump()", "1", 1, "100"),
            method("clo", "Counter", "reset", "reset()", "2", 1, "0"),
            method("clo", "", "largest", "largest()", "3", 3, "100"),
            method("clo", "", "unused_generic", "unused_generic()", "2", 1, "0"),
            method(
                "clo",
                "tests",
                "classifies",
                "private classifies()",
                "1",
                1,
                "100",
            ),
            method("clo", "tests", "bumps", "private bumps()", "1", 1, "100"),
        ]
        .concat();
        let expected = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<crap_result>\n  <project/>\n  <timestamp>2026-12-08 10:00:00</timestamp>\n  <stats>\n    <name>Method Crap Stats</name>\n    <methodCount>7</methodCount>\n    <crapMethodCount>0</crapMethodCount>\n    <crapLoad>0</crapLoad>\n    <totalCrap>13.03</totalCrap>\n    <crapMethodPercent>0</crapMethodPercent>\n  </stats>\n  <methods>\n{methods}  </methods>\n</crap_result>\n"
        );

        assert_eq!(expected, write_crap4j(&[fixture()], 1_796_724_000));
    }

    #[test]
    fn a_method_at_the_threshold_is_crappy_and_carries_a_load() {
        // Complexity 5 and never run: c²+c = 30, PHP's threshold.
        let source = "fn tangled(a: bool, b: bool, c: bool, d: bool) {\n    if a {}\n    if b {}\n    if c {}\n    if d {}\n}\n";
        let file = work_file(source, (1..=6).map(|line| (line, 0)));

        let document = write_crap4j(&[file], 0);

        for expected in [
            "<timestamp>1970-01-01 00:00:00</timestamp>",
            "<crapMethodCount>1</crapMethodCount>",
            // 5·(1−0) + 5/30 rounds to 5.
            "<crapLoad>5</crapLoad>\n    <totalCrap>30</totalCrap>",
            "<crapMethodPercent>100</crapMethodPercent>",
            "<crap>30</crap>\n        <complexity>5</complexity>\n        <coverage>0</coverage>\n        <crapLoad>5</crapLoad>",
        ] {
            assert!(document.contains(expected), "{expected}\n{document}");
        }
    }

    #[test]
    fn both_documents_print_a_method_with_the_same_crap_index() {
        // Complexity 11 at 50% line coverage: CRAP is exactly 26.125, and
        // PHP's sprintf takes the exact half to the even digit (D-056).
        let source = format!("fn f(a: bool) {{\n{}}}\n", "    if a {}\n".repeat(10));
        let file = work_file(&source, (1..=12).map(|line| (line, u64::from(line <= 6))));

        let clover = write(std::slice::from_ref(&file), 0, false);
        let crap4j = write_crap4j(&[file], 0);

        assert!(crap4j.contains("<crap>26.12</crap>"), "{crap4j}");
        assert!(
            clover.contains(r#"complexity="11" crap="26.12""#),
            "{clover}"
        );
    }

    #[test]
    fn a_number_prints_as_phps_report_number() {
        for (value, printed) in [
            (1.0, "1"),
            (50.0, "50"),
            (37.5, "37.5"),
            (0.0, "0"),
            (100.0, "100"),
            (85.714_285, "85.71"),
            (26.125, "26.12"),
            (4.125, "4.12"),
        ] {
            assert_eq!(printed, report_number(value), "{value}");
        }
        assert_eq!("50.00", two_places(50.0));
    }

    #[test]
    fn a_method_is_covered_only_when_every_line_of_it_ran() {
        // Entered but not run whole: its row counts 1, the metric counts 0.
        let source = "pub fn half(a: bool) {\n    if a {\n        work();\n    }\n}\n";
        let file = work_file(source, [(1, 1), (2, 1), (3, 0), (5, 1)]);

        let document = write(&[file], 0, false);

        assert!(
            document.contains(
                r#"name="half" visibility="public" complexity="2" crap="2.06" count="1"/>"#
            ),
            "{document}"
        );
        assert!(
            document.contains(r#"methods="1" coveredmethods="0""#),
            "{document}"
        );
    }

    #[test]
    fn every_llvm_cov_line_is_one_element() {
        // Value parity (PHP's D-101): each DA line is a statement or a method
        // row. A covered element is a statement that ran or a method that ran
        // whole, so classify, entered and run in part, is not one (D-056).
        let file = fixture();
        let document = write(std::slice::from_ref(&file), 0, false);
        let covered = file.lines.values().filter(|hits| **hits > 0).count();

        assert!(document.contains(&format!(
            r#"elements="{}" coveredelements="{}"/>"#,
            file.lines.len(),
            covered - 1
        )));
    }
}
