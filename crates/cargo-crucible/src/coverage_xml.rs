//! PHPUnit's coverage XML (D-051): `index.xml` and one document per source
//! file, from llvm-cov's lines and `syn`'s structure, as Clover is (D-039).

use crate::clover::{SourceFile, crap, escape, line_counts, measured, report_number, two_places};

const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<phpunit xmlns=\"https://schema.phpunit.de/coverage/1.0\">\n";

/// A file's path from the root, as PHP strips its prefix.
fn relative<'a>(path: &'a str, root: &str) -> &'a str {
    path.strip_prefix(root)
        .and_then(|rest| rest.strip_prefix('/'))
        .unwrap_or(path)
}

fn percent(part: u64, whole: u64) -> String {
    two_places(if whole == 0 {
        0.0
    } else {
        100.0 * part as f64 / whole as f64
    })
}

/// The build facts `index.xml` names.
pub struct Build<'a> {
    /// Seconds since the epoch, `--reproducible`-aware (D-041).
    pub time: u64,
    pub crucible: &'a str,
    /// `rustc`'s version.
    pub runtime: &'a str,
    /// `cargo llvm-cov`'s version.
    pub driver: &'a str,
}

/// Every document, `index.xml` first, each as (file name, text).
pub fn write(files: &[SourceFile], root: &str, build: &Build<'_>) -> Vec<(String, String)> {
    let mut documents = vec![(String::new(), String::new())];
    let mut listed = String::new();
    let (mut total, mut comments, mut executable, mut executed) = (0, 0, 0, 0);
    let (mut functions, mut tested) = (0, 0);

    for file in files {
        let relative = relative(&file.path, root);
        let name = format!("{}.xml", sha1(relative.as_bytes()));
        let hash = sha1(file.source.as_bytes());
        let (loc, comment) = line_counts(&file.source);
        total += loc;
        comments += comment;
        executable += file.lines.len() as u64;
        executed += file.lines.values().filter(|hits| **hits > 0).count() as u64;

        let mut units = String::new();
        for (function, coverage, ran, _) in measured(file) {
            functions += 1;
            tested += u64::from(ran);
            let span: Vec<u64> = (function.start..=function.end)
                .filter_map(|line| file.lines.get(&line).copied())
                .collect();
            let signature = if function.visibility == "public" {
                format!("{}()", function.name)
            } else {
                format!("{} {}()", function.visibility, function.name)
            };
            units.push_str(&format!(
                "    <function name=\"{}\" signature=\"{}\" start=\"{}\" end=\"{}\" crap=\"{}\" executable=\"{}\" executed=\"{}\" coverage=\"{}\"/>\n",
                escape(&function.name),
                escape(&signature),
                function.start,
                function.end,
                report_number(crap(function.complexity, coverage)),
                span.len(),
                span.iter().filter(|hits| **hits > 0).count(),
                report_number(coverage),
            ));
        }

        let coverage: String = file
            .lines
            .iter()
            .filter(|(_, hits)| **hits > 0)
            .map(|(line, hits)| format!("      <line nr=\"{line}\" count=\"{hits}\"/>\n"))
            .collect();

        let (directory, base) = match relative.rsplit_once('/') {
            Some((directory, base)) => (directory, base),
            None => (".", relative),
        };
        documents.push((
            name.clone(),
            format!(
                "{HEAD}  <file name=\"{}\" path=\"{}\" hash=\"{hash}\">\n{units}    <coverage>\n{coverage}    </coverage>\n{}  </file>\n</phpunit>\n",
                escape(base),
                escape(directory),
                source(&file.source),
            ),
        ));
        listed.push_str(&format!(
            "    <file name=\"{}\" href=\"{name}\" hash=\"{hash}\"/>\n",
            escape(relative)
        ));
    }

    documents[0] = (
        "index.xml".to_string(),
        format!(
            "{HEAD}  <build time=\"{}\" coverage=\"crucible {}\">\n    <runtime name=\"Rust\" version=\"{}\" url=\"https://www.rust-lang.org/\"/>\n    <driver name=\"llvm-cov\" version=\"{}\"/>\n  </build>\n  <project source=\"{}\">\n    <directory name=\"/\">\n      <totals>\n        <lines total=\"{total}\" comments=\"{comments}\" code=\"{}\" executable=\"{executable}\" executed=\"{executed}\" percent=\"{}\"/>\n        <methods count=\"0\" tested=\"0\" percent=\"0.00\"/>\n        <functions count=\"{functions}\" tested=\"{tested}\" percent=\"{}\"/>\n        <classes count=\"0\" tested=\"0\" percent=\"0.00\"/>\n        <traits count=\"0\" tested=\"0\" percent=\"0.00\"/>\n      </totals>\n{listed}    </directory>\n  </project>\n</phpunit>\n",
            date(build.time),
            escape(build.crucible),
            escape(build.runtime),
            escape(build.driver),
            escape(root),
            total - comments,
            percent(executed, executable),
            percent(tested, functions),
        ),
    );
    documents
}

/// The `<source>` element: each line's tokens, an empty line empty.
fn source(text: &str) -> String {
    if text.is_empty() {
        return "    <source/>\n".to_string();
    }
    let mut body = String::new();
    for (index, line) in text.split('\n').enumerate() {
        let number = index + 1;
        let tokens = tokens(line);
        if tokens.is_empty() {
            body.push_str(&format!("      <line no=\"{number}\"/>\n"));
            continue;
        }
        let joined: Vec<String> = tokens
            .into_iter()
            .map(|(name, text)| format!("<token name=\"{name}\">{}</token>", escape(&text)))
            .collect();
        body.push_str(&format!(
            "      <line no=\"{number}\">\n        {}\n      </line>\n",
            joined.join("\n        ")
        ));
    }
    format!("    <source>\n{body}    </source>\n")
}

/// The hex SHA-1 of `bytes`: PHP's `sha1()`, which names each file's document.
pub fn sha1(bytes: &[u8]) -> String {
    let mut state: [u32; 5] = [
        0x6745_2301,
        0xEFCD_AB89,
        0x98BA_DCFE,
        0x1032_5476,
        0xC3D2_E1F0,
    ];
    let mut message = bytes.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&((bytes.len() as u64) * 8).to_be_bytes());

    for block in message.as_chunks::<64>().0 {
        let mut words = [0u32; 80];
        for (index, word) in block.as_chunks::<4>().0.iter().enumerate() {
            words[index] = u32::from_be_bytes(*word);
        }
        for index in 16..80 {
            words[index] =
                (words[index - 3] ^ words[index - 8] ^ words[index - 14] ^ words[index - 16])
                    .rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = state;
        for (index, word) in words.iter().enumerate() {
            let (f, k) = match index {
                0..=19 => ((b & c) | (!b & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let next = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*word);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, next);
        }
        for (value, add) in state.iter_mut().zip([a, b, c, d, e]) {
            *value = value.wrapping_add(add);
        }
    }

    state.iter().map(|word| format!("{word:08x}")).collect()
}

/// PHP's `date('D M j G:i:s T Y')` in UTC.
pub fn date(seconds: u64) -> String {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let (days, of_day) = (seconds / 86_400, seconds % 86_400);
    let (year, month, day) = crate::events::civil(days as i64);
    format!(
        "{} {} {day} {}:{:02}:{:02} UTC {year}",
        DAYS[(days % 7) as usize],
        MONTHS[(month - 1) as usize],
        of_day / 3600,
        of_day % 3600 / 60,
        of_day % 60,
    )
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
    fn sha1_matches_its_test_vectors() {
        assert_eq!("da39a3ee5e6b4b0d3255bfef95601890afd80709", sha1(b""));
        assert_eq!("a9993e364706816aba3e25717850c26c9cd0d89d", sha1(b"abc"));
        assert_eq!(
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1",
            sha1(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq")
        );
    }

    #[test]
    fn the_date_is_phps() {
        assert_eq!("Thu Jan 1 0:00:00 UTC 1970", date(0));
        assert_eq!("Tue Dec 8 21:28:05 UTC 2026", date(1_796_765_285));
    }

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
