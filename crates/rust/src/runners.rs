//! Runners (D-044): one that reads standard input gets a `.crucible.md`'s
//! blocks of its tag piped in; one that cannot is a report source, running
//! the tool's own tests. Crucible reads back the result of either.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Deserialize;

use crate::runner::TestOptions;

/// The result shapes Crucible accepts from a runner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultFormat {
    /// `vitest run --reporter=json`, PHP D-212's contract.
    VitestJson,
    /// JUnit XML.
    Junit,
    /// Crucible's own per-test document.
    CrucibleTestsJson,
}

/// A configured runner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Runner {
    /// The block tag a stdin runner takes, or a report source's step name.
    pub name: String,
    pub argv: Vec<String>,
    /// Takes a document's blocks of its tag on standard input.
    pub stdin: bool,
    /// The name the runner gives piped code, as it appears in a failure.
    pub source: Option<String>,
    pub format: ResultFormat,
    pub filter: Vec<String>,
    pub skip: Vec<String>,
    pub list: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct RunnerSpec {
    argv: Vec<String>,
    #[serde(default)]
    stdin: bool,
    #[serde(default)]
    source: Option<String>,
    format: String,
    #[serde(default)]
    filter: Vec<String>,
    #[serde(default)]
    skip: Vec<String>,
    #[serde(default)]
    list: Vec<String>,
}

/// One test a runner reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestResult {
    pub name: String,
    /// The file the runner names for the test, as it names it.
    pub file: Option<String>,
    /// The line in the compiled file, which is the Markdown's line.
    pub line: Option<usize>,
    pub outcome: TestOutcome,
    pub output: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestOutcome {
    Passed,
    Failed,
    Skipped,
}

/// The entries of a `[*.metadata.crucible.<table>]` table, each read as `T`;
/// `noun` names one in an error. No table is no entries.
pub fn specs<T: serde::de::DeserializeOwned>(
    metadata: &serde_json::Value,
    table: &str,
    noun: &str,
) -> Result<Vec<(String, T)>> {
    let Some(configured) = metadata
        .get("crucible")
        .and_then(|crucible| crucible.get(table))
    else {
        return Ok(Vec::new());
    };
    let Some(configured) = configured.as_object() else {
        bail!("`metadata.crucible.{table}` must be a table");
    };
    configured
        .iter()
        .map(|(name, value)| {
            serde_json::from_value(value.clone())
                .map(|spec| (name.clone(), spec))
                .with_context(|| format!("invalid {noun} `{name}`"))
        })
        .collect()
}

/// The runners a `[*.metadata.crucible.runners]` table configures, by tag.
pub fn configured(metadata: &serde_json::Value) -> Result<BTreeMap<String, Runner>> {
    let mut runners = BTreeMap::new();

    for (tag, spec) in specs::<RunnerSpec>(metadata, "runners", "runner")? {
        let tag = &tag;
        if spec.argv.is_empty() {
            bail!("the runner `{tag}` has an empty argv");
        }
        let format = match spec.format.as_str() {
            "vitest-json" => ResultFormat::VitestJson,
            "junit" => ResultFormat::Junit,
            "crucible-tests-json" => ResultFormat::CrucibleTestsJson,
            other => bail!(
                "unknown result format `{other}` for the runner `{tag}`; \
                 supported: vitest-json, junit, crucible-tests-json"
            ),
        };

        runners.insert(
            tag.clone(),
            Runner {
                name: tag.clone(),
                argv: spec.argv,
                stdin: spec.stdin,
                source: spec.source,
                format,
                filter: spec.filter,
                skip: spec.skip,
                list: spec.list,
            },
        );
    }

    Ok(runners)
}

/// `cargo metadata`'s JSON parsed once, with its packages' canonical
/// directories ready for repeated runner lookups.
pub struct Configured {
    document: serde_json::Value,
    packages: Vec<(PathBuf, usize)>,
}

impl Configured {
    pub fn new(metadata: &str) -> Result<Self> {
        let document: serde_json::Value =
            serde_json::from_str(metadata).context("cargo metadata is not JSON")?;
        let packages = document["packages"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .filter_map(|(index, package)| {
                let directory = package["manifest_path"]
                    .as_str()
                    .and_then(|manifest| Path::new(manifest).parent())?;
                let directory = directory
                    .canonicalize()
                    .unwrap_or_else(|_| directory.to_path_buf());
                Some((directory, index))
            })
            .collect();
        Ok(Self { document, packages })
    }

    /// The report sources the workspace's table and each selected package's
    /// table configure, each with the directory it runs in.
    pub fn report_sources(
        &self,
        root: &Path,
        directories: &[PathBuf],
    ) -> Result<Vec<(PathBuf, Runner)>> {
        let mut sources = configured(&self.document["metadata"])?
            .into_values()
            .filter(|runner| !runner.stdin)
            .map(|runner| (root.to_path_buf(), runner))
            .collect::<Vec<_>>();

        for (directory, index) in &self.packages {
            if !directories.contains(directory) {
                continue;
            }
            let package = &self.document["packages"][*index];
            for runner in configured(&package["metadata"])?.into_values() {
                if !runner.stdin {
                    sources.push((directory.clone(), runner));
                }
            }
        }

        Ok(sources)
    }

    /// The names of every runner the workspace's and its packages' tables
    /// configure: suites a selection can name (D-046).
    pub fn names(&self) -> Result<Vec<String>> {
        let mut names = configured(&self.document["metadata"])?
            .into_keys()
            .collect::<Vec<_>>();
        for package in self.document["packages"].as_array().into_iter().flatten() {
            names.extend(configured(&package["metadata"])?.into_keys());
        }
        names.sort();
        names.dedup();
        Ok(names)
    }

    /// The runners for the package whose manifest sits in `directory`: the
    /// workspace's table, then the package's, which replaces a workspace
    /// runner for the same tag.
    pub fn for_package(&self, directory: &Path) -> Result<Vec<Runner>> {
        let canonical = directory
            .canonicalize()
            .unwrap_or_else(|_| directory.to_path_buf());
        let mut runners = configured(&self.document["metadata"])?;
        if let Some((_, index)) = self
            .packages
            .iter()
            .find(|(package, _)| *package == canonical)
        {
            runners.extend(configured(&self.document["packages"][*index]["metadata"])?);
        }
        Ok(runners.into_values().collect())
    }
}

/// The report sources the workspace's table and each selected package's
/// table configure, each with the directory it runs in.
pub fn report_sources(
    metadata: &str,
    root: &Path,
    directories: &[PathBuf],
) -> Result<Vec<(PathBuf, Runner)>> {
    Configured::new(metadata)?.report_sources(root, directories)
}

/// The names of every runner the workspace's and its packages' tables configure:
/// suites a selection can name (D-046).
pub fn names(metadata: &str) -> Result<Vec<String>> {
    Configured::new(metadata)?.names()
}

/// Whether a runner's exit is a failure its tests do not explain: it exited
/// non-zero and reported no failing test, as Vitest does for a file it
/// refuses ("No test files found").
pub fn unexplained_failure(success: bool, tests: &[TestResult]) -> bool {
    !success && !tests.iter().any(|test| test.outcome == TestOutcome::Failed)
}

/// A report source's test id: the file the runner names for it, from `root`,
/// or the runner's name when it names none.
pub fn report_id(root: &Path, runner: &str, test: &TestResult) -> String {
    match &test.file {
        Some(file) => {
            let file = Path::new(file);
            test_id(file.strip_prefix(root).unwrap_or(file), test)
        }
        None => test_id(Path::new(runner), test),
    }
}

/// A test's id: its document, its name, and its line when known.
pub fn test_id(document: &Path, test: &TestResult) -> String {
    match test.line {
        Some(line) => format!("{} - {} (line {line})", document.display(), test.name),
        None => format!("{} - {}", document.display(), test.name),
    }
}

/// The tests a runner lists, from Vitest's `list --json` document.
pub fn listed(text: &str) -> Result<Vec<(String, Option<String>)>> {
    let tests: Vec<serde_json::Value> =
        serde_json::from_str(text).context("the list is not Vitest's JSON list")?;
    Ok(tests
        .iter()
        .filter_map(|test| {
            let name = test["name"].as_str()?.to_string();
            Some((name, test["file"].as_str().map(str::to_string)))
        })
        .collect())
}

/// A document's blocks tagged `tag` as one file, every other line blank so
/// line N is the Markdown's line N; `None` when it holds no such block.
pub fn compile(markdown: &str, tag: &str) -> Option<String> {
    let mut out = Vec::new();
    let mut open: Option<(char, usize, bool)> = None;
    let mut found = false;

    for line in markdown.lines() {
        match (open, crate::markdown::fence(line)) {
            (None, Some((character, length, info))) => {
                let ours = info
                    .split(|c: char| c == ',' || c.is_whitespace())
                    .next()
                    .is_some_and(|first| first == tag);
                found |= ours;
                open = Some((character, length, ours));
                out.push("");
            }
            (Some((character, length, _)), Some((closing, closing_length, info)))
                if closing == character && closing_length >= length && info.is_empty() =>
            {
                open = None;
                out.push("");
            }
            (Some((_, _, true)), _) => out.push(line),
            _ => out.push(""),
        }
    }

    found.then(|| out.join("\n") + "\n")
}

/// The runner's command: its argv with `{results}` filled, and the run's
/// filter and exclusions through its templates at `{options}`, or last.
pub fn command(runner: &Runner, results: &Path, options: TestOptions<'_>) -> Vec<String> {
    let fill = |template: &[String], value: &str| {
        template
            .iter()
            .map(|arg| arg.replace("{}", value))
            .collect::<Vec<_>>()
    };

    // An option the runner has no template for is not passed: it runs more.
    let mut passed = Vec::new();
    if let Some(filter) = options.filter
        && !runner.filter.is_empty()
    {
        passed.extend(fill(&runner.filter, filter));
    }
    if !runner.skip.is_empty() {
        for name in options.skip {
            passed.extend(fill(&runner.skip, name));
        }
    }

    // `{options}` places them, as before Node's `-`; without it they go last.
    let mut args = Vec::new();
    let mut placed = false;
    for arg in &runner.argv {
        if arg == "{options}" {
            args.append(&mut passed);
            placed = true;
        } else {
            args.push(arg.replace("{results}", &results.display().to_string()));
        }
    }
    if !placed {
        args.append(&mut passed);
    }

    args
}

/// The tests in a runner's result. A test without a line of its own takes the
/// first `source:N` in its failure, `source` the name of the piped code.
pub fn read(format: ResultFormat, text: &str, source: Option<&str>) -> Result<Vec<TestResult>> {
    let mut tests = match format {
        ResultFormat::VitestJson => vitest(text)?,
        ResultFormat::Junit => junit(text)?,
        ResultFormat::CrucibleTestsJson => crucible_tests(text)?,
    };

    if let Some(source) = source {
        for test in &mut tests {
            if test.line.is_none() {
                test.line = line_in(&test.output, source);
            }
        }
    }

    Ok(tests)
}

/// The first `compiled:N` in `text`.
fn line_in(text: &str, compiled: &str) -> Option<usize> {
    let mut rest = text;
    while let Some(found) = rest.find(compiled) {
        let after = &rest[found + compiled.len()..];
        if let Some(digits) = after.strip_prefix(':') {
            let number = digits
                .chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>();
            if let Ok(line) = number.parse() {
                return Some(line);
            }
        }
        rest = after;
    }
    None
}

fn vitest(text: &str) -> Result<Vec<TestResult>> {
    let document: serde_json::Value =
        serde_json::from_str(text).context("the result is not Vitest's JSON")?;
    let files = document["testResults"]
        .as_array()
        .context("Vitest's JSON has no `testResults`")?;
    let mut tests = Vec::new();

    for file in files {
        for test in file["assertionResults"].as_array().into_iter().flatten() {
            let outcome = match test["status"].as_str() {
                Some("passed") => TestOutcome::Passed,
                Some("failed") => TestOutcome::Failed,
                _ => TestOutcome::Skipped,
            };
            tests.push(TestResult {
                file: file["name"].as_str().map(str::to_string),
                name: test["fullName"]
                    .as_str()
                    .or(test["title"].as_str())
                    .unwrap_or_default()
                    .to_string(),
                line: test["location"]["line"].as_u64().map(|line| line as usize),
                outcome,
                output: test["failureMessages"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|message| message.as_str())
                    .collect::<Vec<_>>()
                    .join("\n"),
            });
        }
    }

    Ok(tests)
}

fn crucible_tests(text: &str) -> Result<Vec<TestResult>> {
    #[derive(Deserialize)]
    struct Document {
        tests: Vec<Test>,
    }
    #[derive(Deserialize)]
    struct Test {
        name: String,
        #[serde(default)]
        file: Option<String>,
        #[serde(default)]
        line: Option<usize>,
        outcome: String,
        #[serde(default)]
        output: String,
    }

    let document: Document =
        serde_json::from_str(text).context("the result is not Crucible's tests JSON")?;

    document
        .tests
        .into_iter()
        .map(|test| {
            let outcome = match test.outcome.as_str() {
                "passed" => TestOutcome::Passed,
                "failed" => TestOutcome::Failed,
                "skipped" => TestOutcome::Skipped,
                other => bail!("unknown outcome `{other}` for `{}`", test.name),
            };
            Ok(TestResult {
                file: test.file,
                name: test.name,
                line: test.line,
                outcome,
                output: test.output,
            })
        })
        .collect()
}

/// JUnit's `<testcase>` elements: a `failure` or `error` child fails one, a
/// `skipped` child skips it; the child's message and text are its output.
fn junit(text: &str) -> Result<Vec<TestResult>> {
    if !text.contains("<testsuite") && !text.contains("<testcase") {
        bail!("the result is not JUnit XML");
    }

    let mut tests = Vec::new();
    let mut rest = text;

    while let Some(start) = rest.find("<testcase") {
        let after = &rest[start..];
        let Some(tag_end) = after.find('>') else {
            bail!("an unclosed <testcase> in the JUnit XML");
        };
        let tag = &after[..tag_end];
        let name = attribute(tag, "name").unwrap_or_default();

        let (body, next) = if tag.ends_with('/') {
            ("", &after[tag_end + 1..])
        } else {
            let Some(close) = after.find("</testcase>") else {
                bail!("an unclosed <testcase> in the JUnit XML");
            };
            (
                &after[tag_end + 1..close],
                &after[close + "</testcase>".len()..],
            )
        };

        let child = ["failure", "error", "skipped"]
            .into_iter()
            .filter_map(|kind| body.find(&format!("<{kind}")).map(|at| (at, kind)))
            .min();
        let (outcome, output) = match child {
            None => (TestOutcome::Passed, String::new()),
            Some((at, kind)) => {
                let element = &body[at..];
                let open_end = element.find('>').unwrap_or(element.len());
                let open = &element[..open_end];
                let message = attribute(open, "message").unwrap_or_default();
                let inner = if open.ends_with('/') {
                    String::new()
                } else {
                    let close = format!("</{kind}>");
                    let content = &element[(open_end + 1).min(element.len())..];
                    let content = content.find(&close).map_or(content, |end| &content[..end]);
                    unescape(
                        content
                            .trim()
                            .trim_start_matches("<![CDATA[")
                            .trim_end_matches("]]>"),
                    )
                };
                let outcome = if kind == "skipped" {
                    TestOutcome::Skipped
                } else {
                    TestOutcome::Failed
                };
                let output = [message, inner]
                    .into_iter()
                    .filter(|part| !part.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n");
                (outcome, output)
            }
        };

        tests.push(TestResult {
            file: attribute(tag, "file"),
            name,
            line: None,
            outcome,
            output,
        });
        rest = next;
    }

    Ok(tests)
}

/// An attribute's value in a start tag, unescaped.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let mut rest = tag;
    loop {
        let found = rest.find(&format!("{name}=\""))?;
        let boundary = rest[..found]
            .chars()
            .last()
            .is_some_and(char::is_whitespace);
        let value = &rest[found + name.len() + 2..];
        if boundary {
            let end = value.find('"')?;
            return Some(unescape(&value[..end]));
        }
        rest = value;
    }
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;

    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        let entity = &rest[start..];
        let Some(end) = entity.find(';') else {
            out.push_str(entity);
            return out;
        };
        let name = &entity[1..end];
        let decoded = match name {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => name
                .strip_prefix("#x")
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                .or_else(|| name.strip_prefix('#').and_then(|dec| dec.parse().ok()))
                .and_then(char::from_u32),
        };
        match decoded {
            Some(character) => out.push(character),
            None => out.push_str(&entity[..=end]),
        }
        rest = &entity[end + 1..];
    }

    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const VITEST: &str = include_str!("../tests/fixtures/runners/vitest.json");
    const NODE: &str = include_str!("../tests/fixtures/runners/node.xml");
    const PYTEST: &str = include_str!("../tests/fixtures/runners/pytest.xml");

    fn summary(results: &[TestResult]) -> Vec<(&str, Option<usize>, TestOutcome)> {
        results
            .iter()
            .map(|test| (test.name.as_str(), test.line, test.outcome))
            .collect()
    }

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn a_runner_table_names_a_stdin_runner_for_its_tag() {
        let metadata = serde_json::json!({
            "crucible": { "runners": { "js": {
                "argv": ["node", "--input-type=module", "--test-reporter=junit", "-"],
                "stdin": true,
                "source": "[eval1]",
                "format": "junit",
                "filter": ["--test-name-pattern={}"],
            }}}
        });

        let runners = configured(&metadata).expect("runners");

        assert_eq!(
            Runner {
                name: "js".to_string(),
                argv: strings(&["node", "--input-type=module", "--test-reporter=junit", "-"]),
                stdin: true,
                source: Some("[eval1]".to_string()),
                format: ResultFormat::Junit,
                filter: strings(&["--test-name-pattern={}"]),
                skip: Vec::new(),
                list: Vec::new(),
            },
            runners["js"]
        );
        assert!(configured(&serde_json::json!({})).expect("none").is_empty());
    }

    #[test]
    fn an_unknown_format_or_an_empty_argv_is_refused() {
        for runner in [
            serde_json::json!({ "argv": ["x"], "format": "tap" }),
            serde_json::json!({ "argv": [], "format": "junit" }),
            serde_json::json!({ "argv": ["x"] }),
        ] {
            let metadata = serde_json::json!({ "crucible": { "runners": { "x": runner } } });
            assert!(configured(&metadata).is_err(), "{metadata}");
        }
    }

    #[test]
    fn a_tags_blocks_compile_to_one_file_on_the_markdowns_lines() {
        let markdown = "# Cart\n\n```js\nconst a = 1;\n```\n\n```python\nx = 1\n```\n\n~~~js\nconst b = a;\n~~~\n";

        let compiled = compile(markdown, "js").expect("js blocks");

        assert_eq!(
            markdown.lines().count(),
            compiled.lines().count(),
            "{compiled}"
        );
        assert_eq!(Some("const a = 1;"), compiled.lines().nth(3));
        assert_eq!(Some("const b = a;"), compiled.lines().nth(11));
        assert!(!compiled.contains("x = 1"), "{compiled}");
        assert_eq!(None, compile(markdown, "ruby"));
    }

    #[test]
    fn the_command_takes_the_results_path_and_the_options() {
        let runner = Runner {
            name: "pytest".to_string(),
            argv: strings(&["pytest", "-q", "--junitxml={results}"]),
            stdin: false,
            source: None,
            format: ResultFormat::Junit,
            filter: strings(&["-k", "{}"]),
            skip: Vec::new(),
            list: Vec::new(),
        };
        let skip = ["slow".to_string()];

        assert_eq!(
            strings(&["pytest", "-q", "--junitxml=/run/results.xml", "-k", "adds"]),
            command(
                &runner,
                Path::new("/run/results.xml"),
                TestOptions {
                    filter: Some("adds"),
                    skip: &skip,
                    ..TestOptions::default()
                },
            )
        );
    }

    #[test]
    fn the_options_go_where_the_argv_places_them() {
        let runner = Runner {
            name: "js".to_string(),
            argv: strings(&["node", "--test-reporter=junit", "{options}", "-"]),
            stdin: true,
            source: Some("[eval1]".to_string()),
            format: ResultFormat::Junit,
            filter: strings(&["--test-name-pattern={}"]),
            skip: Vec::new(),
            list: Vec::new(),
        };

        assert_eq!(
            strings(&[
                "node",
                "--test-reporter=junit",
                "--test-name-pattern=adds",
                "-"
            ]),
            command(
                &runner,
                Path::new("/run/results.xml"),
                TestOptions {
                    filter: Some("adds"),
                    ..TestOptions::default()
                },
            )
        );
        assert_eq!(
            strings(&["node", "--test-reporter=junit", "-"]),
            command(
                &runner,
                Path::new("/run/results.xml"),
                TestOptions::default()
            )
        );
    }

    #[test]
    fn vitests_json_gives_each_tests_line() {
        let tests = read(ResultFormat::VitestJson, VITEST, None).expect("vitest");

        assert_eq!(
            vec![
                ("adds", Some(8), TestOutcome::Passed),
                ("breaks", Some(14), TestOutcome::Failed),
            ],
            summary(&tests)
        );
        assert!(tests[1].output.contains("2 !== 3"), "{}", tests[1].output);
    }

    #[test]
    fn junit_takes_a_failures_line_from_its_source() {
        let node =
            read(ResultFormat::Junit, NODE, Some("cart.crucible.md.test.mjs")).expect("node");
        assert_eq!(
            vec![
                ("adds", None, TestOutcome::Passed),
                ("breaks", Some(14), TestOutcome::Failed),
            ],
            summary(&node)
        );
        assert!(node[1].output.contains("2 !== 3"), "{}", node[1].output);

        let piped = NODE.replace(
            "/work/app/tests/cart.crucible.md.test.mjs",
            "/work/app/[eval1]",
        );
        let piped = read(ResultFormat::Junit, &piped, Some("[eval1]")).expect("piped");
        assert_eq!(Some(14), piped[1].line);

        let pytest =
            read(ResultFormat::Junit, PYTEST, Some("test_py_crucible_md.py")).expect("pytest");
        assert_eq!(
            vec![
                ("test_adds", None, TestOutcome::Passed),
                ("test_breaks", Some(12), TestOutcome::Failed),
            ],
            summary(&pytest)
        );
        assert!(
            pytest[1].output.contains("assert 1 + 1 == 3"),
            "{}",
            pytest[1].output
        );
        assert_eq!(
            None,
            read(ResultFormat::Junit, PYTEST, None).expect("pytest")[1].line
        );
    }

    #[test]
    fn a_skipped_junit_case_is_skipped() {
        let xml = r#"<testsuites><testcase name="later"><skipped message="todo"/></testcase><testcase name="error"><error message="boom">x.py:3: boom</error></testcase></testsuites>"#;

        assert_eq!(
            vec![
                ("later", None, TestOutcome::Skipped),
                ("error", Some(3), TestOutcome::Failed),
            ],
            summary(&read(ResultFormat::Junit, xml, Some("x.py")).expect("junit"))
        );
    }

    #[test]
    fn crucibles_own_document_is_read_as_written() {
        let json = r#"{"schema_version":1,"tests":[
            {"name":"adds","line":4,"outcome":"passed"},
            {"name":"breaks","line":9,"outcome":"failed","output":"2 != 3"},
            {"name":"later","outcome":"skipped"}]}"#;

        let tests = read(ResultFormat::CrucibleTestsJson, json, None).expect("crucible");
        assert_eq!(
            vec![
                ("adds", Some(4), TestOutcome::Passed),
                ("breaks", Some(9), TestOutcome::Failed),
                ("later", None, TestOutcome::Skipped),
            ],
            summary(&tests)
        );
        assert_eq!("2 != 3", tests[1].output);
    }

    #[test]
    fn a_package_runner_replaces_the_workspaces_for_its_name() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = directory.path().canonicalize().expect("canonical");
        let runner = |argv: &str| serde_json::json!({ "argv": [argv], "format": "junit" });
        let metadata = serde_json::json!({
            "metadata": { "crucible": { "runners": { "js": runner("workspace"), "py": runner("py") } } },
            "packages": [{
                "manifest_path": root.join("Cargo.toml"),
                "metadata": { "crucible": { "runners": { "js": runner("package") } } },
            }],
        });

        let runners = Configured::new(&metadata.to_string())
            .expect("metadata")
            .for_package(&root)
            .expect("runners");

        assert_eq!(
            vec![("js", "package"), ("py", "py")],
            runners
                .iter()
                .map(|runner| (runner.name.as_str(), runner.argv[0].as_str()))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn every_configured_runner_is_a_suite_name() {
        let runner = serde_json::json!({ "argv": ["x"], "format": "junit" });
        let metadata = serde_json::json!({
            "metadata": { "crucible": { "runners": { "e2e": runner } } },
            "packages": [
                { "metadata": { "crucible": { "runners": { "vitest": runner, "js": runner } } } },
                { "metadata": null },
            ],
        });

        assert_eq!(
            vec!["e2e", "js", "vitest"],
            names(&metadata.to_string()).expect("names")
        );
    }

    #[test]
    fn a_report_source_runs_where_its_table_is() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = directory.path().canonicalize().expect("canonical");
        let app = root.join("app");
        let other = root.join("other");
        let suite = |argv: &str| serde_json::json!({ "argv": [argv], "format": "vitest-json" });
        let piped = serde_json::json!({ "argv": ["node"], "stdin": true, "format": "junit" });
        let package = |directory: &Path, runners: serde_json::Value| {
            serde_json::json!({
                "manifest_path": directory.join("Cargo.toml"),
                "metadata": { "crucible": { "runners": runners } },
            })
        };
        let metadata = serde_json::json!({
            "metadata": { "crucible": { "runners": { "e2e": suite("workspace") } } },
            "packages": [
                package(&app, serde_json::json!({ "vitest": suite("app"), "js": piped })),
                package(&other, serde_json::json!({ "vitest": suite("other") })),
            ],
        });

        let sources = report_sources(&metadata.to_string(), &root, std::slice::from_ref(&app))
            .expect("sources");

        assert_eq!(
            vec![
                (root.clone(), "e2e", "workspace"),
                (app.clone(), "vitest", "app")
            ],
            sources
                .iter()
                .map(|(directory, runner)| {
                    (
                        directory.clone(),
                        runner.name.as_str(),
                        runner.argv[0].as_str(),
                    )
                })
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_runner_that_fails_without_a_failing_test_fails_the_step() {
        let failed = TestResult {
            file: None,
            name: "breaks".to_string(),
            line: None,
            outcome: TestOutcome::Failed,
            output: String::new(),
        };
        let passed = TestResult {
            outcome: TestOutcome::Passed,
            ..failed.clone()
        };

        assert!(unexplained_failure(false, &[]));
        assert!(unexplained_failure(false, std::slice::from_ref(&passed)));
        assert!(!unexplained_failure(false, &[passed.clone(), failed]));
        assert!(!unexplained_failure(true, &[passed]));
        assert!(!unexplained_failure(true, &[]));
    }

    #[test]
    fn a_report_sources_test_is_named_by_its_file() {
        let root = Path::new("/work/app");

        let vitest = read(ResultFormat::VitestJson, VITEST, None).expect("vitest");
        assert_eq!(
            "tests/cart.crucible.md.test.mjs - breaks (line 14)",
            report_id(root, "vitest", &vitest[1])
        );

        let node = read(ResultFormat::Junit, NODE, None).expect("node");
        assert_eq!(
            "tests/cart.crucible.md.test.mjs - adds",
            report_id(root, "node", &node[0])
        );

        let json =
            r#"{"tests":[{"name":"adds","file":"spec/cart.rb","line":4,"outcome":"passed"}]}"#;
        let own = read(ResultFormat::CrucibleTestsJson, json, None).expect("own");
        assert_eq!(
            "spec/cart.rb - adds (line 4)",
            report_id(root, "rspec", &own[0])
        );

        let pytest = read(ResultFormat::Junit, PYTEST, None).expect("pytest");
        assert_eq!("pytest - test_adds", report_id(root, "pytest", &pytest[0]));
    }

    #[test]
    fn a_test_is_named_by_its_document_and_line() {
        let test = |line| TestResult {
            file: None,
            name: "adds".to_string(),
            line,
            outcome: TestOutcome::Passed,
            output: String::new(),
        };

        assert_eq!(
            "tests/cart.crucible.md - adds (line 8)",
            test_id(Path::new("tests/cart.crucible.md"), &test(Some(8)))
        );
        assert_eq!(
            "tests/cart.crucible.md - adds",
            test_id(Path::new("tests/cart.crucible.md"), &test(None))
        );
    }

    #[test]
    fn vitests_list_names_its_tests() {
        let list = r#"[{"name":"adds","file":"/work/app/tests/cart.crucible.md.test.mjs"},{"name":"breaks","file":"/work/app/tests/cart.crucible.md.test.mjs"}]"#;

        let file = Some("/work/app/tests/cart.crucible.md.test.mjs".to_string());
        assert_eq!(
            vec![
                ("adds".to_string(), file.clone()),
                ("breaks".to_string(), file)
            ],
            listed(list).expect("list")
        );
        assert!(listed("tests/cart > adds").is_err());
    }

    #[test]
    fn a_result_that_is_not_the_shape_is_an_error() {
        assert!(read(ResultFormat::VitestJson, "not json", None).is_err());
        assert!(read(ResultFormat::Junit, "plain text", None).is_err());
    }
}
