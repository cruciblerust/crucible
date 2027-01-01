//! Clover, OpenClover and Crap4J documents (D-039), in PHP Crucible's document
//! shape: an LCOV document's line hits, and the method structure a language's
//! `Structure` reads from each file's text. Taken in from cargo-crucible
//! 0.1.8's `clover.rs`; reading Rust's structure with `syn` stays there.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// What a language says of a source file's text, which the documents need and
/// only a reader of that language can tell.
pub trait Structure {
    /// Every method or function, in source order.
    fn methods(&self, source: &str) -> Vec<Method>;
    /// The lines of the text and how many of them hold only comments.
    fn line_counts(&self, source: &str) -> (u64, u64);
    /// One line as the language's tokens: each token's name and text.
    fn tokens(&self, line: &str) -> Vec<(&'static str, String)>;
    /// The runtime's name and its site, as PHPUnit's coverage XML names it.
    fn runtime(&self) -> (&'static str, &'static str);
    /// The coverage driver's name.
    fn driver(&self) -> &'static str;
}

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

/// One source file to report: its LCOV lines and branches, and its text.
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

/// The methods the coverage tool measured, each with its line coverage in percent,
/// whether a line of it ran, and whether every line of it ran: PHP counts a
/// method covered only then (D-056). A function with no measured line was not
/// compiled for this target (`#[cfg]`) and is not reported, as its lines are
/// not (D-039).
pub fn measured(source: &SourceFile, structure: &dyn Structure) -> Vec<(Method, f64, bool, bool)> {
    structure
        .methods(&source.source)
        .into_iter()
        .filter_map(|method| {
            let mut total = 0usize;
            let mut executed = 0usize;
            for line in method.start..=method.end {
                if let Some(hits) = source.lines.get(&line) {
                    total += 1;
                    executed += usize::from(*hits > 0);
                }
            }
            if total == 0 {
                return None;
            }
            let coverage = 100.0 * executed as f64 / total as f64;
            Some((method, coverage, executed > 0, executed == total))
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

pub fn escape(value: &str) -> String {
    crate::escape::xml(value)
}

fn add(into: &mut Counts, from: &Counts) {
    for (key, value) in from {
        *into.entry(key).or_default() += value;
    }
}

/// One file's body and counts.
fn file(source: &SourceFile, open: bool, structure: &dyn Structure) -> (String, Counts) {
    let (loc, comments) = structure.line_counts(&source.source);
    let mut counts = Counts::new();
    counts.insert("loc", loc);
    counts.insert("ncloc", loc - comments);
    counts.insert("classes", 0);

    let mut method_rows = BTreeMap::new();

    for (method, coverage, ran, whole) in measured(source, structure) {
        // The row's count says whether the method was entered; the metric
        // counts it covered only when all of it ran (D-056).
        let count = u64::from(ran);

        *counts.entry("complexity").or_default() += method.complexity;
        *counts.entry("methods").or_default() += 1;
        *counts.entry("coveredmethods").or_default() += u64::from(whole);

        if method_rows.contains_key(&method.start) {
            continue;
        }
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
pub fn write(
    files: &[SourceFile],
    timestamp: u64,
    open: bool,
    structure: &dyn Structure,
) -> String {
    let mut sorted: Vec<&SourceFile> = files.iter().collect();
    sorted.sort_by(|a, b| a.path.cmp(&b.path));

    let mut packages: Vec<(String, String, Counts)> = Vec::new();
    let mut totals = Counts::new();

    for source in sorted {
        let (body, counts) = file(source, open, structure);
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
pub fn write_crap4j(files: &[SourceFile], timestamp: u64, structure: &dyn Structure) -> String {
    const THRESHOLD: f64 = 30.0;
    let mut sorted: Vec<&SourceFile> = files.iter().collect();
    sorted.sort_by(|a, b| a.path.cmp(&b.path));

    let (mut count, mut crappy, mut total_crap, mut total_load) = (0u64, 0u64, 0.0, 0.0);
    let mut rows = String::new();

    for source in sorted {
        for (method, coverage, ..) in measured(source, structure) {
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
    let (year, month, day) = crucible_events::civil((timestamp / 86_400) as i64);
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
pub fn two_places(value: f64) -> String {
    format!("{value:.2}")
}

/// A CRAP index or a coverage percentage as PHP's Clover, OpenClover, Crap4J
/// and coverage XML method rows print it: two places, then no trailing zero
/// and no bare point, so `1`, `50`, `37.5`, and `26.12` for 26.125 (D-056).
pub fn report_number(value: f64) -> String {
    two_places(value)
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
