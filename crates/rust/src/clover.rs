//! Clover and OpenClover documents (D-039): the lib's writers
//! (`crucible-report`), fed llvm-cov's line hits and the method structure read
//! here with `syn`.

use syn::visit::{self, Visit};

pub use crucible_report::clover::{Method, SourceFile, Structure, from_lcov};

/// Rust's structure, read with `syn`; its tokens are `coverage_xml`'s.
pub struct RustSource;

impl Structure for RustSource {
    fn methods(&self, source: &str) -> Vec<Method> {
        methods(source)
    }
    fn line_counts(&self, source: &str) -> (u64, u64) {
        line_counts(source)
    }
    fn tokens(&self, line: &str) -> Vec<(&'static str, String)> {
        crate::coverage_xml::tokens(line)
    }
    fn runtime(&self) -> (&'static str, &'static str) {
        ("Rust", "https://www.rust-lang.org/")
    }
    fn driver(&self) -> &'static str {
        "llvm-cov"
    }
}

/// The Clover document, or OpenClover's when `open`.
pub fn write(files: &[SourceFile], timestamp: u64, open: bool) -> String {
    crucible_report::clover::write(files, timestamp, open, &RustSource)
}

/// The Crap4J document.
pub fn write_crap4j(files: &[SourceFile], timestamp: u64) -> String {
    crucible_report::clover::write_crap4j(files, timestamp, &RustSource)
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crucible_report::clover::crap;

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
