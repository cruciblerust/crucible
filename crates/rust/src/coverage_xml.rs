//! PHPUnit's coverage XML (D-051): the lib's writer (`crucible-report`), fed
//! llvm-cov's lines and Rust's structure; a line's tokens are read here.

pub use crucible_report::coverage_xml::{Build, sha1};

use crate::clover::{RustSource, SourceFile};

/// Every document, `index.xml` first, each as (file name, text).
pub fn write(files: &[SourceFile], root: &str, build: &Build<'_>) -> Vec<(String, String)> {
    crucible_report::coverage_xml::write(files, root, build, &RustSource)
}

/// The source as tokens per line, lossless: joined, the tokens give the text back.
pub fn tokens(line: &str) -> Vec<(&'static str, String)> {
    let chars: Vec<char> = line.chars().collect();
    let mut tokens = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        let start = index;
        let c = chars[index];
        let name = if c.is_whitespace() {
            while index < chars.len() && chars[index].is_whitespace() {
                index += 1;
            }
            "T_WHITESPACE"
        } else if line[byte(&chars, index)..].starts_with("//")
            || line[byte(&chars, index)..].starts_with("/*")
        {
            // A comment runs to the line's end; a block comment's next lines
            // are lexed as they come, losslessly if not by name.
            index = chars.len();
            "T_COMMENT"
        } else if c == '"' {
            index += 1;
            while index < chars.len() && chars[index] != '"' {
                index += if chars[index] == '\\' { 2 } else { 1 };
            }
            index = (index + 1).min(chars.len());
            "T_CONSTANT_ENCAPSED_STRING"
        } else if c.is_ascii_digit() {
            while index < chars.len()
                && (chars[index].is_ascii_alphanumeric()
                    || chars[index] == '_'
                    || chars[index] == '.')
            {
                index += 1;
            }
            "T_LNUMBER"
        } else if c.is_alphabetic() || c == '_' {
            while index < chars.len() && (chars[index].is_alphanumeric() || chars[index] == '_') {
                index += 1;
            }
            "T_STRING"
        } else {
            index += 1;
            punctuation(c)
        };
        tokens.push((name, chars[start..index].iter().collect()));
    }
    tokens
}

fn byte(chars: &[char], index: usize) -> usize {
    chars[..index].iter().map(|c| c.len_utf8()).sum()
}

/// PHP's names for a punctuation character.
fn punctuation(c: char) -> &'static str {
    match c {
        '!' => "T_EXCLAMATION_MARK",
        '"' => "T_DOUBLE_QUOTES",
        '$' => "T_DOLLAR",
        '%' => "T_PERCENT",
        '&' => "T_AMPERSAND",
        '(' => "T_OPEN_BRACKET",
        ')' => "T_CLOSE_BRACKET",
        '*' => "T_MULT",
        '+' => "T_PLUS",
        ',' => "T_COMMA",
        '-' => "T_MINUS",
        '.' => "T_DOT",
        '/' => "T_DIV",
        ':' => "T_COLON",
        ';' => "T_SEMICOLON",
        '<' => "T_LT",
        '=' => "T_EQUAL",
        '>' => "T_GT",
        '?' => "T_QUESTION_MARK",
        '@' => "T_AT",
        '[' => "T_OPEN_SQUARE",
        ']' => "T_CLOSE_SQUARE",
        '^' => "T_CARET",
        '`' => "T_BACKTICK",
        '{' => "T_OPEN_CURLY",
        '|' => "T_PIPE",
        '}' => "T_CLOSE_CURLY",
        '~' => "T_TILDE",
        _ => "T_UNKNOWN",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn a_lines_tokens_give_it_back_and_name_what_they_are() {
        for line in [
            "    let s = \"a \\\" b\"; // done",
            "fn main() { x += 1_000; }",
            "/* open",
            "",
        ] {
            let joined: String = tokens(line).into_iter().map(|(_, text)| text).collect();
            assert_eq!(line, joined);
        }
        let named = tokens("let s = \"x\"; // c");
        assert_eq!(("T_STRING", "let".to_string()), named[0]);
        assert_eq!(("T_WHITESPACE", " ".to_string()), named[1]);
        assert_eq!(("T_EQUAL", "=".to_string()), named[4]);
        assert_eq!(
            ("T_CONSTANT_ENCAPSED_STRING", "\"x\"".to_string()),
            named[6]
        );
        assert_eq!(("T_SEMICOLON", ";".to_string()), named[7]);
        assert_eq!(("T_COMMENT", "// c".to_string()), named[9]);
        assert_eq!(("T_LNUMBER", "1_000".to_string()), tokens("1_000")[0]);
    }

    fn source() -> SourceFile {
        SourceFile {
            path: "/w/src/lib.rs".to_string(),
            package: "probe".to_string(),
            source: "pub fn ran() -> u8 {\n    1\n}\n\n// none\nfn idle(a: bool) -> u8 {\n    if a { 1 } else { 2 }\n}\n"
                .to_string(),
            lines: BTreeMap::from([(1, 2), (2, 2), (3, 2), (6, 0), (7, 0), (8, 0)]),
            branches: (0, 0),
        }
    }

    #[test]
    fn the_index_names_each_files_document_and_the_totals() {
        let build = Build {
            time: 0,
            crucible: "0.1.6",
            runtime: "1.95.0",
            driver: "0.9.4",
        };
        let documents = write(&[source()], "/w", &build);
        let name = format!("{}.xml", sha1(b"src/lib.rs"));

        assert_eq!(
            vec!["index.xml".to_string(), name.clone()],
            documents
                .iter()
                .map(|(name, _)| name.clone())
                .collect::<Vec<_>>()
        );
        let index = &documents[0].1;
        assert!(index.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<phpunit xmlns=\"https://schema.phpunit.de/coverage/1.0\">\n  <build time=\"Thu Jan 1 0:00:00 UTC 1970\" coverage=\"crucible 0.1.6\">\n    <runtime name=\"Rust\" version=\"1.95.0\" url=\"https://www.rust-lang.org/\"/>\n    <driver name=\"llvm-cov\" version=\"0.9.4\"/>\n  </build>\n  <project source=\"/w\">\n    <directory name=\"/\">\n"), "{index}");
        assert!(index.contains("        <lines total=\"8\" comments=\"1\" code=\"7\" executable=\"6\" executed=\"3\" percent=\"50.00\"/>\n        <methods count=\"0\" tested=\"0\" percent=\"0.00\"/>\n        <functions count=\"2\" tested=\"1\" percent=\"50.00\"/>\n        <classes count=\"0\" tested=\"0\" percent=\"0.00\"/>\n        <traits count=\"0\" tested=\"0\" percent=\"0.00\"/>\n"), "{index}");
        assert!(
            index.contains(&format!(
                "    <file name=\"src/lib.rs\" href=\"{name}\" hash=\"{}\"/>\n",
                sha1(source().source.as_bytes())
            )),
            "{index}"
        );
        assert!(
            index.ends_with("    </directory>\n  </project>\n</phpunit>\n"),
            "{index}"
        );
    }

    #[test]
    fn a_files_document_has_its_functions_its_run_lines_and_its_source() {
        let build = Build {
            time: 0,
            crucible: "0.1.6",
            runtime: "1.95.0",
            driver: "0.9.4",
        };
        let documents = write(&[source()], "/w", &build);
        let document = &documents[1].1;

        assert!(
            document.contains(&format!(
                "  <file name=\"lib.rs\" path=\"src\" hash=\"{}\">\n",
                sha1(source().source.as_bytes())
            )),
            "{document}"
        );
        assert!(document.contains("    <function name=\"ran\" signature=\"ran()\" start=\"1\" end=\"3\" crap=\"1\" executable=\"3\" executed=\"3\" coverage=\"100\"/>\n"), "{document}");
        assert!(document.contains("    <function name=\"idle\" signature=\"private idle()\" start=\"6\" end=\"8\" crap=\"6\" executable=\"3\" executed=\"0\" coverage=\"0\"/>\n"), "{document}");
        assert!(document.contains("    <coverage>\n      <line nr=\"1\" count=\"2\"/>\n      <line nr=\"2\" count=\"2\"/>\n      <line nr=\"3\" count=\"2\"/>\n    </coverage>\n"), "{document}");
        assert!(document.contains("      <line no=\"4\"/>\n"), "{document}");
        assert!(document.contains("      <line no=\"5\">\n        <token name=\"T_COMMENT\">// none</token>\n      </line>\n"), "{document}");
        assert!(
            document.ends_with("    </source>\n  </file>\n</phpunit>\n"),
            "{document}"
        );
    }
}
