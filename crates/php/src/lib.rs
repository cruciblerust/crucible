//! crucible's PHP runner, built into the binary.
//!
//! The runner is PHP: it has to run inside the project's own `php` to load
//! the project's classes. Its files are part of this crate, so a crucible
//! binary carries the runner it was tested with. [`Runner::install`] writes
//! them, with the rules, to a folder of their own once per build, and
//! [`Runner::command`] starts one `php` on one test file. The runner writes
//! the file's events to stdout, one JSON line each.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use crucible_rules::RULES_JSON;

/// What a test file's name ends with.
pub const SUFFIX: &str = ".crucible.md";

/// The oldest PHP the PHP side runs on, as `PHP_VERSION_ID` and as said (D-077).
pub const PHP_FLOOR: (u32, &str) = (80400, "8.4");

/// Whether `php` is a PHP the PHP side runs on: its version, or why not.
///
/// Asks it for `PHP_VERSION_ID` and `PHP_VERSION`, so a PHP older than the
/// floor is refused by name before any test file runs, never by a syntax
/// error halfway through the runner.
pub fn php_version(php: &str) -> Result<String, String> {
    let output = std::process::Command::new(php)
        .args(["-n", "-r", "echo PHP_VERSION_ID, ' ', PHP_VERSION;"])
        .output()
        .map_err(|e| format!("{php} did not start: {e}"))?;
    let said = String::from_utf8_lossy(&output.stdout);
    judge_version(php, said.trim())
}

/// The verdict on what `php` said its version is: `"<id> <version>"`.
pub fn judge_version(php: &str, said: &str) -> Result<String, String> {
    let (id, version) = said
        .split_once(' ')
        .and_then(|(id, version)| Some((id.parse::<u32>().ok()?, version)))
        .ok_or_else(|| format!("{php} did not say its version: {said:?}"))?;
    if id < PHP_FLOOR.0 {
        return Err(format!(
            "the PHP side runs on PHP {} or newer, and {php} is PHP {version}",
            PHP_FLOOR.1
        ));
    }
    Ok(version.to_owned())
}

/// The runner's files, by their path inside its folder: each embedded from
/// `runner/` under the same path, so a path is written once.
const FILES: &[(&str, &str)] = crucible_rules::runner_files![
    "runner.php",
    "graph.php",
    "impact.php",
    "duplication.php",
    "functions.php",
    "src/Arch.php",
    "src/ArchCall.php",
    "src/AssertionFailed.php",
    "src/Assertions.php",
    "src/Binary.php",
    "src/Browser/Browsing.php",
    "src/Browser/HttpRequest.php",
    "src/Browser/HttpResponse.php",
    "src/Browser/KernelHandler.php",
    "src/Browser/Names.php",
    "src/Browser/Page.php",
    "src/Browser/ProtocolError.php",
    "src/Browser/RequestHandler.php",
    "src/Browser/Selector.php",
    "src/Context.php",
    "src/Coverage.php",
    "src/Double/Argument.php",
    "src/Double/DoubleCreationException.php",
    "src/Double/DoubleState.php",
    "src/Double/Factory.php",
    "src/Double/InvocationCount.php",
    "src/Double/MethodStub.php",
    "src/Double/MockApi.php",
    "src/Double/MockBuilder.php",
    "src/Double/MockInterface.php",
    "src/Double/Mockery.php",
    "src/Double/Runtime.php",
    "src/Each.php",
    "src/Events.php",
    "src/Eventually.php",
    "src/Expectation.php",
    "src/Export.php",
    "src/Filter.php",
    "src/Gen.php",
    "src/Graph.php",
    "src/Inline.php",
    "src/Markdown.php",
    "src/Memo.php",
    "src/MoreMatchers.php",
    "src/Observe/Deferred.php",
    "src/Observe/Docs.php",
    "src/Observe/Files.php",
    "src/Observe/Observer.php",
    "src/Observe/Probes.php",
    "src/Observe/Run.php",
    "src/Observe/Values.php",
    "src/PHPStan/AssertConditions.php",
    "src/PHPStan/Collectors/CrucibleDataCollector.php",
    "src/PHPStan/Collectors/MethodNotCoveredCollector.php",
    "src/PHPStan/Coverage/CoverageSource.php",
    "src/PHPStan/Coverage/ObservedTypes.php",
    "src/PHPStan/Coverage/Path.php",
    "src/PHPStan/Coverage/Status.php",
    "src/PHPStan/AssertMethodTypeSpecifyingExtension.php",
    "src/PHPStan/AssertStaticMethodTypeSpecifyingExtension.php",
    "src/PHPStan/ExpectationChainReturnTypeExtension.php",
    "src/PHPStan/ExpectationNarrowing.php",
    "src/PHPStan/ExpectationSteps.php",
    "src/PHPStan/ExpectationSubjectTypeSpecifyingExtension.php",
    "src/PHPStan/ExpectFunctionReturnTypeExtension.php",
    "src/PHPStan/Rules/CrucibleDataRule.php",
    "src/PHPStan/Rules/MethodNotCoveredRule.php",
    "src/PHPStan/Rules/ObservedIterableTypeRule.php",
    "src/PHPStan/Rules/SensitiveParameterLoggedRule.php",
    "src/PHPStan/Rules/SensitiveParameterVisitor.php",
    "src/PHPStan/Rules/SensitiveValue.php",
    "src/PhpUnit/Assert.php",
    "src/PhpUnit/AssertionFailedError.php",
    "src/PhpUnit/ComparisonFailure.php",
    "src/PhpUnit/Constraint.php",
    "src/PhpUnit/Exception.php",
    "src/PhpUnit/ExpectationFailedException.php",
    "src/PhpUnit/Exporter.php",
    "src/PhpUnit/MoreAssertions.php",
    "src/PhpUnit/LogicalNot.php",
    "src/PhpUnit/Names.php",
    "src/References.php",
    "src/Registry.php",
    "src/Runner.php",
    "src/Running.php",
    "src/Snapshot.php",
    "src/Shape.php",
    "src/Skipped.php",
    "src/TestCall.php",
    "src/TestCase.php",
    "src/UsesCall.php",
    ;
    ("rules.json", RULES_JSON),
    ("phpstan/autoload.php", include_str!("../runner/phpstan/autoload.php")),
    ("phpstan/bootstrap.php", include_str!("../runner/phpstan/bootstrap.php")),
    ("phpstan/extension.neon", include_str!("../runner/phpstan/extension.neon")),
];

/// Exit code of a runner that could not read or load its file.
pub const NOT_LOADED: i32 = 2;

/// Turns a loaded Xdebug off for a process that does not need it, unless the
/// caller already chose a mode. Xdebug in its default mode slows every start
/// and, with no debugger listening, writes a warning to stderr, which keeps a
/// clean run out of the result cache.
fn quiet_xdebug(command: &mut Command) {
    if std::env::var_os("XDEBUG_MODE").is_none() {
        command.env("XDEBUG_MODE", "off");
    }
}

crucible_rules::runner_handle!("crucible-php", "runner.php", FILES);

impl Runner {
    /// `php` running `file`, a path relative to `root`, with `bootstrap`
    /// loaded first: the project's autoloader, so tests reach its classes,
    /// what the run `declared`, and what it `asked`.
    pub fn command(
        &self,
        php: &str,
        root: &Path,
        bootstrap: Option<&Path>,
        declared: &Declarations,
        asked: &Asked,
        file: &str,
    ) -> Command {
        let mut command = Command::new(php);
        for (name, value) in declared.ini.iter().chain(asked.ini) {
            command.arg("-d").arg(format!("{name}={value}"));
        }
        let wants_xdebug = asked.coverage.is_some()
            || asked.observe.is_some()
            || declared
                .ini
                .iter()
                .chain(asked.ini)
                .any(|(name, _)| name.starts_with("xdebug."));
        if !wants_xdebug {
            quiet_xdebug(&mut command);
        }
        command
            .arg(self.0.file("runner.php"))
            .arg(self.0.file("rules.json"))
            .arg(bootstrap.map(Path::as_os_str).unwrap_or_default())
            .arg(root)
            .arg(file)
            .arg(declared.names.join(","))
            .arg(declared.source.join(","))
            .arg(asked.filter.unwrap_or_default())
            .arg(asked.coverage.map(Path::as_os_str).unwrap_or_default())
            .arg(asked.observe.map(Path::as_os_str).unwrap_or_default())
            .arg(declared.browser.unwrap_or_default())
            .current_dir(root);
        if !asked.exclude.is_empty() {
            command.env("CRUCIBLE_EXCLUDE_FILTERS", asked.exclude.join("\u{1f}"));
        }
        if let Some(memo) = asked.memo {
            command.env("CRUCIBLE_MEMO_DIR", memo);
        }
        if let Some(selection) = asked.selection {
            command.env("CRUCIBLE_SELECTION", selection);
        }
        command.env("CRUCIBLE_REPEAT", asked.repeat.to_string());
        command.env("CRUCIBLE_RETRIES", asked.retries.to_string());
        if let Some((part, of)) = asked.shard {
            command.env("CRUCIBLE_SHARD", format!("{}/{of}", part + 1));
        }
        if asked.stop_on_failure {
            command.env("CRUCIBLE_STOP_ON_FAILURE", "1");
        }
        if asked.list_only {
            command.env("CRUCIBLE_LIST_ONLY", "1");
        }
        if let Some(line) = asked.line {
            command.env("CRUCIBLE_LINE", line.to_string());
        }
        if let Some(group) = asked.heading_group {
            command.env("CRUCIBLE_HEADING_GROUP", group);
        }
        command
    }
}

impl Runner {
    /// `php` reading each test file's dependency closure: it takes
    /// `{"tests": [...]}` on stdin and answers `{"closures": {...}}`
    /// (`runner/graph.php`). Used for result-cache fingerprints.
    pub fn graph(&self, php: &str, root: &Path, bootstrap: Option<&Path>) -> Command {
        let mut command = Command::new(php);
        quiet_xdebug(&mut command);
        command
            .arg(self.0.file("graph.php"))
            .arg(root)
            .arg(bootstrap.map(Path::as_os_str).unwrap_or_default())
            .current_dir(root);
        command
    }

    /// `php` reading which of the test files reach a changed file: it takes
    /// `{"tests": [...], "changed": [...]}` on stdin and answers
    /// `{"selected": [...]}` (`runner/impact.php`).
    pub fn impact(&self, php: &str, root: &Path, bootstrap: Option<&Path>) -> Command {
        let mut command = Command::new(php);
        quiet_xdebug(&mut command);
        command
            .arg(self.0.file("impact.php"))
            .arg(root)
            .arg(bootstrap.map(Path::as_os_str).unwrap_or_default())
            .current_dir(root);
        command
    }

    /// `php` asking the project's phpcpd-next for the clones `settings`
    /// finds, a JSON object with `paths`: it answers `{"clones": N, "places":
    /// [...]}` (`runner/duplication.php`).
    pub fn duplication(
        &self,
        php: &str,
        root: &Path,
        bootstrap: Option<&Path>,
        settings: &str,
    ) -> Command {
        let mut command = Command::new(php);
        command
            .arg(self.0.file("duplication.php"))
            .arg(root)
            .arg(bootstrap.map(Path::as_os_str).unwrap_or_default())
            .arg(settings)
            .current_dir(root);
        command
    }
}

/// What one run asks of a runner, beside what the project declares.
#[derive(Debug, Default, Clone, Copy)]
pub struct Asked<'a> {
    /// The pattern a test's id must match to run (`--filter`).
    pub filter: Option<&'a str>,
    /// Patterns that must not match (`--exclude-filter`).
    pub exclude: &'a [&'a str],
    /// Where the runner writes the lines each test ran (`--coverage`).
    pub coverage: Option<&'a Path>,
    /// Where the runner writes the types each source function was called
    /// with and returned (`--observe-types`).
    pub observe: Option<&'a Path>,
    /// The run's shared memo folder (`memo()`/`fixture()`).
    pub memo: Option<&'a Path>,
    /// Selection criteria JSON (`--tag`, `--ref`, `--group`).
    pub selection: Option<&'a str>,
    /// Number of times to run each selected test.
    pub repeat: usize,
    /// Additional attempts for a failing test.
    pub retries: usize,
    /// Run only tests assigned to this stable shard.
    pub shard: Option<(usize, usize)>,
    /// Stop this file after its first failed test.
    pub stop_on_failure: bool,
    /// Emit the selected tests as JSON lines instead of running them.
    pub list_only: bool,
    /// Run only the test declared at or above this Markdown line.
    pub line: Option<u64>,
    /// Run only the tests under this H2 group of the document (`Markdown::plan`
    /// ids), or `prologue` for those above the first H2.
    pub heading_group: Option<&'a str>,
    /// PHP settings that load the coverage driver, after the declared ones.
    pub ini: &'a [(&'a str, &'a str)],
}

/// What a run declares to each runner; none of it is ever inferred.
#[derive(Debug, Default, Clone, Copy)]
pub struct Declarations<'a> {
    /// The foreign-name declarations (`phpunit`).
    pub names: &'a [&'a str],
    /// The folders, relative to the root, holding the code the project owns,
    /// which arch rules read.
    pub source: &'a [&'a str],
    /// The PHP settings `php` starts with.
    pub ini: &'a [(&'a str, &'a str)],
    /// The class that answers a page's requests, when the run drives a
    /// browser: the runner then answers Crucible's browser names.
    pub browser: Option<&'a str>,
}

/// The test files under `paths`, relative to `root`, with `/` between parts,
/// sorted. A path that is a file is taken as it is; a folder is searched
/// whole for `*.crucible.md` files. Inline `.php` tests inside the declared
/// `source` folders ([`inline`]) are a legacy shape and are only discovered
/// when `[scan] php` matches ([`discover_with`]); the default is Markdown only.
/// A path outside `root` is refused: ids are relative to the root.
pub fn discover(root: &Path, paths: &[PathBuf], source: &[&str]) -> io::Result<Vec<String>> {
    discover_with(root, paths, source, &[])
}

/// [`discover`], optionally also finding inline `.php` tests matching the
/// explicit `[scan] php` glob patterns (relative to the root). A matching
/// `.php` file is an inline test only when it holds `#[Check]` or `@crucible`.
pub fn discover_with(
    root: &Path,
    paths: &[PathBuf],
    _source: &[&str],
    scan: &[String],
) -> io::Result<Vec<String>> {
    let mut found = Vec::new();
    for path in paths {
        let path = if path.is_absolute() {
            path.clone()
        } else {
            root.join(path)
        };
        if path.is_dir() {
            walk(root, &path, scan, &mut found)?;
        } else if path.is_file() {
            let relative = relative_to(root, &path)?;
            if !path.extension().is_some_and(|extension| extension == "php")
                || scan
                    .iter()
                    .any(|pattern| crucible_rules::glob::matches(pattern, &relative))
            {
                found.push(path);
            }
        } else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("{} is no file or folder", path.display()),
            ));
        }
    }
    if !scan.is_empty() {
        let mut by_prefix: std::collections::BTreeMap<String, Vec<String>> =
            std::collections::BTreeMap::new();
        for pattern in scan {
            by_prefix
                .entry(crucible_rules::glob::root_prefix(pattern))
                .or_default()
                .push(pattern.clone());
        }
        for (prefix, patterns) in by_prefix {
            let start = if prefix.is_empty() {
                root.to_path_buf()
            } else {
                root.join(prefix.trim_end_matches('/'))
            };
            if start.is_dir() {
                scan_root(root, &start, &patterns, &mut found)?;
            }
        }
    }

    let mut relative = found
        .iter()
        .map(|path| relative_to(root, path))
        .collect::<io::Result<Vec<_>>>()?;
    relative.sort();
    relative.dedup();
    Ok(relative)
}

fn relative_to(root: &Path, path: &Path) -> io::Result<String> {
    path.strip_prefix(root)
        .map(|inside| {
            inside
                .components()
                .map(|part| part.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/")
        })
        .map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{} is outside {}", path.display(), root.display()),
            )
        })
}

fn scan_root(root: &Path, dir: &Path, scan: &[String], found: &mut Vec<PathBuf>) -> io::Result<()> {
    walk_dir(root, dir, scan, true, false, true, found)
}

fn walk(root: &Path, dir: &Path, scan: &[String], found: &mut Vec<PathBuf>) -> io::Result<()> {
    walk_dir(root, dir, scan, false, true, false, found)
}

#[allow(clippy::too_many_arguments)]
fn walk_dir(
    root: &Path,
    dir: &Path,
    scan: &[String],
    skip_heavy: bool,
    markdown: bool,
    ignore_unreadable: bool,
    found: &mut Vec<PathBuf>,
) -> io::Result<()> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) if ignore_unreadable => return Ok(()),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        let kind = entry.file_type()?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if kind.is_dir() {
            if skip_heavy
                && (name.starts_with('.')
                    || matches!(name.as_ref(), "node_modules" | "vendor" | "target"))
            {
                continue;
            }
            walk_dir(
                root,
                &path,
                scan,
                skip_heavy,
                markdown,
                ignore_unreadable,
                found,
            )?;
        } else if !kind.is_file() {
            continue;
        } else if (markdown && name.ends_with(SUFFIX)) || php_candidate(root, &path, &name, scan) {
            found.push(path);
        }
    }
    Ok(())
}

fn php_candidate(root: &Path, path: &Path, name: &str, scan: &[String]) -> bool {
    name.ends_with(".php")
        && scan.iter().any(|pattern| {
            relative_to(root, path)
                .is_ok_and(|relative| crucible_rules::glob::matches(pattern, &relative))
        })
        && inline(&fs::read_to_string(path).unwrap_or_default())
}

/// Whether PHP source holds tests in Crucible's inline dialect, as Crucible's
/// own pre-filter reads it: a check attribute, or a docblock line that is
/// `@crucible` and an expression (`runner/src/Inline.php`). `@crucible-…` is
/// another tag.
pub fn inline(source: &str) -> bool {
    source.contains("#[Check")
        || source.contains("Crucible\\Attributes\\Check")
        || source.lines().any(|line| {
            let tag = line
                .trim_start_matches([' ', '\t'])
                .trim_start_matches('*')
                .trim_start_matches([' ', '\t']);
            tag.strip_prefix("@crucible")
                .is_some_and(|rest| rest.starts_with([' ', '\t']) && !rest.trim().is_empty())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(command: &Command) -> Option<String> {
        command
            .get_envs()
            .find(|(name, _)| *name == "XDEBUG_MODE")
            .and_then(|(_, value)| value.map(|v| v.to_string_lossy().into_owned()))
    }

    #[test]
    fn xdebug_is_off_unless_the_run_wants_it() {
        if std::env::var_os("XDEBUG_MODE").is_some() {
            return;
        }
        let command = |asked: &Asked, ini: &[(&str, &str)]| {
            let declared = Declarations {
                ini,
                ..Declarations::default()
            };
            let runner = Runner::install(
                &std::env::temp_dir().join(format!("crucible-xdebug-{}", std::process::id())),
            )
            .unwrap();
            runner.command(
                "php",
                Path::new("."),
                None,
                &declared,
                asked,
                "a.crucible.md",
            )
        };
        assert_eq!(
            Some("off".to_owned()),
            mode(&command(&Asked::default(), &[]))
        );
        let coverage = Asked {
            coverage: Some(Path::new("c")),
            ..Asked::default()
        };
        assert_eq!(None, mode(&command(&coverage, &[])));
        assert_eq!(
            None,
            mode(&command(&Asked::default(), &[("xdebug.mode", "debug")]))
        );
    }

    #[test]
    fn a_php_older_than_the_floor_is_refused_by_name() {
        assert_eq!(Ok("8.4.0".to_owned()), judge_version("php", "80400 8.4.0"));
        assert_eq!(Ok("8.6.0".to_owned()), judge_version("php", "80600 8.6.0"));
        assert_eq!(
            Err("the PHP side runs on PHP 8.4 or newer, and php8.3 is PHP 8.3.37".to_owned()),
            judge_version("php8.3", "80337 8.3.37")
        );
        assert!(
            judge_version("php", "")
                .unwrap_err()
                .contains("did not say its version")
        );
    }

    #[test]
    fn the_php_on_path_is_one_the_side_runs_on() {
        assert!(php_version("php").is_ok(), "{:?}", php_version("php"));
        assert!(
            php_version("no-such-php")
                .unwrap_err()
                .contains("did not start")
        );
    }

    #[test]
    fn every_runner_file_is_built_in() {
        fn php_files(dir: &Path, found: &mut Vec<PathBuf>) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    php_files(&path, found);
                } else if path.extension().is_some_and(|ext| ext == "php") {
                    found.push(path);
                }
            }
        }
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("runner");
        let mut found = Vec::new();
        php_files(&dir, &mut found);
        let mut on_disk: Vec<String> = found
            .iter()
            .map(|path| {
                path.strip_prefix(&dir)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        on_disk.sort();
        let mut built_in: Vec<&str> = FILES
            .iter()
            .map(|(path, _)| *path)
            .filter(|p| p.ends_with(".php"))
            .collect();
        built_in.sort_unstable();
        assert_eq!(on_disk, built_in);
    }

    #[test]
    fn discovery_finds_only_test_files_sorted_and_relative() {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixture");
        let found = discover(
            &fixture,
            &[PathBuf::from("tests"), PathBuf::from("tests/Unit")],
            &[],
        )
        .unwrap();
        assert_eq!(
            vec![
                "tests/Unit/PhpUnit.crucible.md",
                "tests/Unit/Runner.crucible.md",
                "tests/Unit/Steps.crucible.md"
            ],
            found
        );
    }

    #[test]
    fn inline_tests_are_opt_in_through_scan_patterns() {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixture");
        let everything = [
            PathBuf::from("tests"),
            PathBuf::from("src"),
            PathBuf::from("inline"),
        ];
        // The default discovers Markdown tests only.
        assert!(
            !discover(&fixture, &everything, &["inline"])
                .unwrap()
                .iter()
                .any(|file| file.ends_with(".php"))
        );
        let declared = discover_with(
            &fixture,
            &everything,
            &["inline"],
            &["inline/**/*.php".to_owned()],
        )
        .unwrap();
        assert!(
            declared.contains(&"inline/Temperature.php".to_owned()),
            "{declared:?}"
        );
        // Read with no inline tests in it: the source the arch rules read.
        assert!(
            !declared.iter().any(|file| file.starts_with("src/")),
            "{declared:?}"
        );
    }

    #[test]
    fn inline_tests_are_a_check_or_a_doctest_line_and_no_other_tag() {
        assert!(inline("#[Check(args: [1], returns: 2)]"));
        assert!(inline("use LucianoPereira\\Crucible\\Attributes\\Check;"));
        assert!(inline(
            "    /**\n     * @crucible expect(1)->toBe(1)\n     */"
        ));
        assert!(!inline("     * @crucible-equivalent the mutant"));
        assert!(!inline("     * @crucible"));
        assert!(!inline("// says @crucible expect(1) mid-line"));
    }

    #[test]
    fn a_path_outside_the_root_is_refused() {
        let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let file = crate_dir.join("tests/fixture/tests/Unit/Runner.crucible.md");
        assert!(discover(&crate_dir.join("src"), &[file], &[]).is_err());
    }
}
