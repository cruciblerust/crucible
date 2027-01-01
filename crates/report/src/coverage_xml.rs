//! PHPUnit's coverage XML (D-051): `index.xml` and one document per source
//! file, from an LCOV document's lines and a language's `Structure`, as Clover
//! is (D-039). Taken in from cargo-crucible 0.1.8's `coverage_xml.rs`.

use crate::clover::{SourceFile, Structure, crap, escape, measured, report_number, two_places};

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
    /// The runtime's version.
    pub runtime: &'a str,
    /// The coverage driver's version.
    pub driver: &'a str,
}

/// Every document, `index.xml` first, each as (file name, text).
pub fn write(
    files: &[SourceFile],
    root: &str,
    build: &Build<'_>,
    structure: &dyn Structure,
) -> Vec<(String, String)> {
    let mut documents = vec![(String::new(), String::new())];
    let mut listed = String::new();
    let (mut total, mut comments, mut executable, mut executed) = (0, 0, 0, 0);
    let (mut functions, mut tested) = (0, 0);

    for file in files {
        let relative = relative(&file.path, root);
        let name = format!("{}.xml", sha1(relative.as_bytes()));
        let hash = sha1(file.source.as_bytes());
        let (loc, comment) = structure.line_counts(&file.source);
        total += loc;
        comments += comment;
        executable += file.lines.len() as u64;
        executed += file.lines.values().filter(|hits| **hits > 0).count() as u64;

        let mut units = String::new();
        for (function, coverage, ran, _) in measured(file, structure) {
            functions += 1;
            tested += u64::from(ran);
            let mut executable_lines = 0usize;
            let mut executed_lines = 0usize;
            for line in function.start..=function.end {
                if let Some(hits) = file.lines.get(&line) {
                    executable_lines += 1;
                    executed_lines += usize::from(*hits > 0);
                }
            }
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
                executable_lines,
                executed_lines,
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
                source(&file.source, structure),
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
            "{HEAD}  <build time=\"{}\" coverage=\"crucible {}\">\n    <runtime name=\"{}\" version=\"{}\" url=\"{}\"/>\n    <driver name=\"{}\" version=\"{}\"/>\n  </build>\n  <project source=\"{}\">\n    <directory name=\"/\">\n      <totals>\n        <lines total=\"{total}\" comments=\"{comments}\" code=\"{}\" executable=\"{executable}\" executed=\"{executed}\" percent=\"{}\"/>\n        <methods count=\"0\" tested=\"0\" percent=\"0.00\"/>\n        <functions count=\"{functions}\" tested=\"{tested}\" percent=\"{}\"/>\n        <classes count=\"0\" tested=\"0\" percent=\"0.00\"/>\n        <traits count=\"0\" tested=\"0\" percent=\"0.00\"/>\n      </totals>\n{listed}    </directory>\n  </project>\n</phpunit>\n",
            date(build.time),
            escape(build.crucible),
            escape(structure.runtime().0),
            escape(build.runtime),
            escape(structure.runtime().1),
            escape(structure.driver()),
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
fn source(text: &str, structure: &dyn Structure) -> String {
    if text.is_empty() {
        return "    <source/>\n".to_string();
    }
    let mut body = String::new();
    for (index, line) in text.split('\n').enumerate() {
        let number = index + 1;
        let tokens = structure.tokens(line);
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
    fn compress(state: &mut [u32; 5], block: &[u8; 64]) {
        let mut words = [0u32; 80];
        for (index, word) in block.as_chunks::<4>().0.iter().enumerate() {
            words[index] = u32::from_be_bytes(*word);
        }
        for index in 16..80 {
            words[index] =
                (words[index - 3] ^ words[index - 8] ^ words[index - 14] ^ words[index - 16])
                    .rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = *state;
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

    let mut state: [u32; 5] = [
        0x6745_2301,
        0xEFCD_AB89,
        0x98BA_DCFE,
        0x1032_5476,
        0xC3D2_E1F0,
    ];
    let full = bytes.len() / 64 * 64;
    for block in bytes[..full].as_chunks::<64>().0 {
        compress(&mut state, block);
    }
    let rest = &bytes[full..];
    let mut tail = [0u8; 128];
    tail[..rest.len()].copy_from_slice(rest);
    tail[rest.len()] = 0x80;
    let padded = if rest.len() < 56 { 64 } else { 128 };
    tail[padded - 8..padded].copy_from_slice(&((bytes.len() as u64) * 8).to_be_bytes());
    for block in tail[..padded].as_chunks::<64>().0 {
        compress(&mut state, block);
    }

    let mut out = String::with_capacity(40);
    use std::fmt::Write as _;
    for word in state {
        let _ = write!(&mut out, "{word:08x}");
    }
    out
}

/// PHP's `date('D M j G:i:s T Y')` in UTC.
pub fn date(seconds: u64) -> String {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let (days, of_day) = (seconds / 86_400, seconds % 86_400);
    let (year, month, day) = crucible_events::civil(days as i64);
    format!(
        "{} {} {day} {}:{:02}:{:02} UTC {year}",
        DAYS[(days % 7) as usize],
        MONTHS[(month - 1) as usize],
        of_day / 3600,
        of_day % 3600 / 60,
        of_day % 60,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
