//! What a run declares, read from the `crucible.md` at the project's root:
//! the one ` ```json ` fence in it, the document's prose saying why. Nothing
//! is inferred from what the project installs. A project with no root
//! `crucible.md`, or one with no `json` fence, declares nothing.
//!
//! - `bootstrap`: the PHP file loaded before each test file, the project's
//!   autoloader; none is loaded unless declared.
//! - `declare`: the foreign names the runner answers (`phpunit`).
//! - `source`: the folders holding the code the project owns, which arch
//!   rules read.
//! - `ini`: PHP settings each runner starts with.
//! - `environment`: files the application reads as its environment (`.env`):
//!   a change to one selects every test, since no graph reaches it.
//! - `coverage`: the targets a coverage run judges, by name, each a folder
//!   and the least share of its lines the tests must run:
//!   `{"Auth": {"path": "app/Auth", "min": 100}}`.
//! - `checks`: what every run checks beside its tests, by name, each naming
//!   its tool by one key (`checks`):
//!   `{"command": ["npm", "run", "lint"], "timeout": 60}`, a command whose
//!   exit code is the verdict; `{"phpstan": "phpstan.neon"}`, the project's
//!   PHPStan with that configuration, which must find nothing;
//!   `{"phpcpd": ["app"], "clones": 9, "preset": "laravel", "minTokens": 100}`,
//!   the project's phpcpd-next over those paths, which must find exactly that
//!   many clones (also `minLines`, `exclude`).
//! - `impact`: what the class graph cannot see, a folder or file by the test
//!   paths a change under it selects: `{"resources": ["tests/Browser"]}` (`select`).
//! - `vitest`: the run runs the project's Vitest too, `node_modules/.bin/vitest`
//!   or the `binary` named, a runner that speaks its command line:
//!   `{"binary": "scripts/vc-test"}` (`vitest`).
//! - `js`: the run runs the project's JavaScript test files (`*.test.*`,
//!   `*.spec.*`) on warm workers that speak Crucible's event stream
//!   (`crates/js/PROTOCOL.md`): crucible's own runner with `{}`, or the
//!   `runner` named, a script the project's `node` (or the `node` named)
//!   starts: `{"runner": "scripts/vc-test/cli.mjs"}` (`js`). Not with `vitest`.
//! - `browser`: the run drives Chromium through the project's Playwright
//!   (`node_modules`), and a page's requests are answered by this class in the
//!   test's own process: `{"requestHandler": "Tests\\Browser\\Handler"}`
//!   (`browser`).
//!
//! A key crucible does not know refuses the run, so a misspelled declaration
//! never passes as none.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

use serde_json::{Map, Value};

use crucible_rules::frontmatter;

const KNOWN: &str = "bootstrap, declare, source, ini, environment, coverage, checks, impact, vitest, js, browser, plugins, cacheDirectory, tests, typeTests, vars, tags, refs, fixtures";

#[derive(Debug, Default)]
pub struct Declared {
    pub bootstrap: Option<String>,
    pub declare: Vec<String>,
    pub source: Vec<String>,
    pub ini: BTreeMap<String, String>,
    pub environment: Vec<String>,
    pub coverage: BTreeMap<String, Target>,
    pub checks: BTreeMap<String, Check>,
    /// The test paths a change under each folder or file selects.
    pub impact: BTreeMap<String, Vec<String>>,
    /// Where the run's disposable cache lives, relative to the root unless absolute.
    pub cache_directory: Option<String>,
    /// The default test paths when the command line names none.
    pub tests: Option<Vec<String>>,
    /// PHPStan type-test Markdown documents (`*.crucible.md` with `types` fences).
    pub type_tests: Option<TypeTests>,
    /// The Vitest run, by the binary it starts (none: the project's own).
    pub vitest: Option<Option<String>>,
    /// The JavaScript side's run, when declared.
    pub js: Option<Js>,
    /// The class that answers a page's requests, when the run drives a browser.
    pub browser: Option<String>,
    /// The process plugins, by name (the lib's, `crucible_report::plugins`).
    pub plugins: BTreeMap<String, crucible_report::plugins::Plugin>,
}

/// PHPStan type-test files and the configuration to analyse them with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TypeTests {
    pub paths: Vec<String>,
    pub phpstan: Option<String>,
}

/// The JavaScript side's run (`js`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Js {
    /// The runner that speaks the protocol, relative to the root; none:
    /// crucible's own.
    pub runner: Option<String>,
    /// The `node` that starts it; none: `node` on the PATH.
    pub node: Option<String>,
}

/// A check, by the tool it runs.
#[derive(Debug, Clone)]
pub enum Check {
    /// A command run in the root: it passes on exit 0. Past `timeout`
    /// seconds it is killed and errors.
    Command {
        argv: Vec<String>,
        timeout: Option<f64>,
        gate: bool,
    },
    /// The project's `vendor/bin/phpstan` with this configuration: it passes
    /// when PHPStan reports nothing. A gate by default.
    Phpstan { configuration: String, gate: bool },
    /// The project's phpcpd-next over `settings` (`paths`, `preset`,
    /// `minTokens`, `minLines`, `exclude`): it passes when it finds exactly
    /// `clones`.
    Phpcpd {
        settings: Value,
        clones: u64,
        gate: bool,
    },
}

impl Check {
    pub fn gate(&self) -> bool {
        match self {
            Self::Command { gate, .. } | Self::Phpstan { gate, .. } | Self::Phpcpd { gate, .. } => {
                *gate
            }
        }
    }
}

/// A coverage target: the folder it judges and its floor, in percent.
#[derive(Debug)]
pub struct Target {
    pub path: String,
    pub min: f64,
}

impl Declared {
    /// The declarations in `explicit` (relative to the root unless absolute),
    /// or `<root>/crucible.md` when none is given.
    pub fn read_config(root: &Path, explicit: Option<&Path>) -> Result<Self, String> {
        let path = match explicit {
            Some(path) => {
                let path = if path.is_absolute() {
                    path.to_path_buf()
                } else {
                    root.join(path)
                };
                if !path.is_file() {
                    return Err(format!("config file {} does not exist", path.display()));
                }
                path
            }
            None => root.join("crucible.md"),
        };
        let Ok(markdown) = std::fs::read_to_string(&path) else {
            return Ok(Self::default());
        };
        let declared = match frontmatter::frontmatter_block(&markdown)? {
            Some(yaml) => {
                let value = frontmatter::parse_yaml(&yaml)?;
                Self::parse(&serde_json::to_string(&value).map_err(|e| e.to_string())?)?
            }
            None => match json_blocks(&markdown).as_slice() {
                [] => Self::default(),
                [block] => Self::parse(block)?,
                more => {
                    return Err(format!(
                        "crucible.md holds {} json blocks; a run's declarations are one",
                        more.len()
                    ));
                }
            },
        };
        if let Some(bootstrap) = &declared.bootstrap
            && !root.join(bootstrap).is_file()
        {
            return Err(format!(
                "crucible.md declares the bootstrap `{bootstrap}`, which is not there"
            ));
        }
        Ok(declared)
    }

    fn parse(block: &str) -> Result<Self, String> {
        let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(block) else {
            return Err("crucible.md's json block is no JSON object".to_owned());
        };
        let mut declared = Self::default();
        for (key, value) in fields {
            match key.as_str() {
                "bootstrap" => {
                    let Value::String(path) = value else {
                        return Err(
                            "crucible.md declares `bootstrap` as the path of one PHP file"
                                .to_owned(),
                        );
                    };
                    declared.bootstrap = Some(path);
                }
                "declare" => declared.declare = strings(&key, &value)?,
                "source" => declared.source = strings(&key, &value)?,
                "ini" => {
                    let Value::Object(settings) = value else {
                        return Err(
                            "crucible.md declares `ini` as an object of PHP settings".to_owned()
                        );
                    };
                    for (name, setting) in settings {
                        let setting = match setting {
                            Value::String(text) => text,
                            Value::Number(number) => number.to_string(),
                            Value::Bool(on) => if on { "1" } else { "0" }.to_owned(),
                            _ => {
                                return Err(format!(
                                    "crucible.md declares ini `{name}` as neither text, number nor true/false"
                                ));
                            }
                        };
                        declared.ini.insert(name, setting);
                    }
                }
                "environment" => declared.environment = strings(&key, &value)?,
                "cacheDirectory" => {
                    let Value::String(path) = value else {
                        return Err(
                            "crucible.md declares `cacheDirectory` as the path of one folder"
                                .to_owned(),
                        );
                    };
                    if path.trim().is_empty() {
                        return Err(
                            "crucible.md declares `cacheDirectory` as an empty path".to_owned()
                        );
                    }
                    declared.cache_directory = Some(path);
                }
                "tests" => {
                    let list = match value {
                        Value::String(path) => vec![path],
                        value => strings(&key, &value)?,
                    };
                    if list.is_empty() || list.iter().any(|path| path.trim().is_empty()) {
                        return Err(
                            "crucible.md declares `tests` as one or more test paths".to_owned()
                        );
                    }
                    declared.tests = Some(list);
                }
                "typeTests" => {
                    let (paths, phpstan) = match &value {
                        Value::String(path) => (vec![path.clone()], None),
                        Value::Array(_) => (strings(&key, &value)?, None),
                        Value::Object(fields) => {
                            if let Some(unknown) = fields
                                .keys()
                                .find(|k| !matches!(k.as_str(), "path" | "paths" | "phpstan"))
                            {
                                return Err(format!(
                                    "crucible.md declares `typeTests` with an unknown key `{unknown}`"
                                ));
                            }
                            let paths = match fields.get("paths").or_else(|| fields.get("path")) {
                                Some(Value::String(path)) => vec![path.clone()],
                                Some(other) => strings(&key, other)?,
                                None => {
                                    return Err("crucible.md declares `typeTests` without a path"
                                        .to_owned());
                                }
                            };
                            let phpstan = match fields.get("phpstan") {
                                None => None,
                                Some(Value::String(path)) if !path.trim().is_empty() => {
                                    Some(path.clone())
                                }
                                Some(_) => {
                                    return Err(
                                        "crucible.md declares `typeTests.phpstan` as no file"
                                            .to_owned(),
                                    );
                                }
                            };
                            (paths, phpstan)
                        }
                        _ => {
                            return Err(
                                "crucible.md declares `typeTests` as a path, a list of paths or an object"
                                    .to_owned(),
                            );
                        }
                    };
                    if paths.is_empty() || paths.iter().any(|path| path.trim().is_empty()) {
                        return Err("crucible.md declares `typeTests` with no path".to_owned());
                    }
                    declared.type_tests = Some(TypeTests { paths, phpstan });
                }
                "coverage" => {
                    let Value::Object(targets) = value else {
                        return Err(
                            "crucible.md declares `coverage` as an object of targets by name"
                                .to_owned(),
                        );
                    };
                    for (name, target) in targets {
                        let path = target.get("path").and_then(Value::as_str);
                        let min = target.get("min").and_then(Value::as_f64);
                        let (Some(path), Some(min)) = (path, min) else {
                            return Err(format!(
                                "crucible.md declares the coverage target `{name}` without both a `path` and a `min`"
                            ));
                        };
                        if !(0.0..=100.0).contains(&min) {
                            return Err(format!(
                                "crucible.md declares the coverage target `{name}` with a min outside 0 to 100"
                            ));
                        }
                        declared.coverage.insert(
                            name,
                            Target {
                                path: path.trim_end_matches('/').to_owned(),
                                min,
                            },
                        );
                    }
                }
                "checks" => {
                    let Value::Object(checks) = value else {
                        return Err(
                            "crucible.md declares `checks` as an object of checks by name"
                                .to_owned(),
                        );
                    };
                    for (name, check) in checks {
                        let Value::Object(fields) = check else {
                            return Err(format!(
                                "crucible.md declares the check `{name}` as no object"
                            ));
                        };
                        declared
                            .checks
                            .insert(name.clone(), Check::parse(&name, fields)?);
                    }
                }
                "impact" => {
                    let Value::Object(rules) = value else {
                        return Err("crucible.md declares `impact` as an object of test paths by the folder a change is under".to_owned());
                    };
                    for (from, to) in rules {
                        let paths = strings(&format!("impact {from}"), &to)?;
                        if paths.is_empty() {
                            return Err(format!(
                                "crucible.md declares the impact of `{from}` as no test path"
                            ));
                        }
                        let paths = paths
                            .iter()
                            .map(|path| path.trim_end_matches('/').to_owned())
                            .collect();
                        declared
                            .impact
                            .insert(from.trim_end_matches('/').to_owned(), paths);
                    }
                }
                "vitest" => {
                    let binary = match &value {
                        Value::Object(fields) if fields.is_empty() => Some(None),
                        Value::Object(fields) if fields.len() == 1 => fields
                            .get("binary")
                            .and_then(Value::as_str)
                            .filter(|b| !b.is_empty())
                            .map(|b| Some(b.to_owned())),
                        _ => None,
                    };
                    let Some(binary) = binary else {
                        return Err("crucible.md declares `vitest` as {} or {\"binary\": the runner to start in Vitest's place}".to_owned());
                    };
                    declared.vitest = Some(binary);
                }
                "js" => {
                    let refused = || {
                        "crucible.md declares `js` as {}, or with \"runner\": the script that speaks the protocol and \"node\": the node that starts it".to_owned()
                    };
                    let Value::Object(fields) = &value else {
                        return Err(refused());
                    };
                    let mut js = Js::default();
                    for (field, given) in fields {
                        let text = given
                            .as_str()
                            .filter(|text| !text.is_empty())
                            .map(str::to_owned)
                            .ok_or_else(refused)?;
                        match field.as_str() {
                            "runner" => js.runner = Some(text),
                            "node" => js.node = Some(text),
                            _ => return Err(refused()),
                        }
                    }
                    declared.js = Some(js);
                }
                "browser" => {
                    let handler = match &value {
                        Value::Object(fields) if fields.len() == 1 => {
                            fields.get("requestHandler").and_then(Value::as_str)
                        }
                        _ => None,
                    };
                    let Some(handler) = handler.filter(|handler| !handler.is_empty()) else {
                        return Err("crucible.md declares `browser` as {\"requestHandler\": the class that answers a page's requests}".to_owned());
                    };
                    declared.browser = Some(handler.to_owned());
                }
                "plugins" => {
                    let Value::Object(plugins) = value else {
                        return Err(
                            "crucible.md declares `plugins` as an object of plugins by name"
                                .to_owned(),
                        );
                    };
                    let mut specs = Vec::new();
                    for (name, spec) in plugins {
                        let spec = serde_json::from_value(spec).map_err(|e| {
                            format!("crucible.md declares the plugin `{name}` as no plugin: {e}")
                        })?;
                        specs.push((name, spec));
                    }
                    declared.plugins = crucible_report::plugins::configure(specs)
                        .map_err(|e| format!("crucible.md: {e}"))?;
                }
                // Test/scope context keys are read by the runners; the run
                // configuration itself has no use for them.
                "vars" | "tags" | "refs" | "fixtures" => {}
                _ => {
                    return Err(format!(
                        "crucible.md declares `{key}`, which crucible does not know: it knows {KNOWN}"
                    ));
                }
            }
        }
        if declared.js.is_some() && declared.vitest.is_some() {
            return Err("crucible.md declares both `js` and `vitest`: a project's JavaScript tests run on one of them".to_owned());
        }
        Ok(declared)
    }
}

impl Check {
    const TOOLS: &str = "command, phpstan or phpcpd";

    fn parse(name: &str, mut fields: Map<String, Value>) -> Result<Self, String> {
        let tools: Vec<&str> = ["command", "phpstan", "phpcpd"]
            .into_iter()
            .filter(|tool| fields.contains_key(*tool))
            .collect();
        let [tool] = tools.as_slice() else {
            return Err(format!(
                "crucible.md declares the check `{name}` with {} tools; a check names one: {}",
                tools.len(),
                Self::TOOLS
            ));
        };
        let gate = match fields.remove("gate") {
            None => *tool == "phpstan",
            Some(Value::Bool(on)) => on,
            Some(_) => {
                return Err(format!(
                    "crucible.md declares the check `{name}` with `gate` as neither true nor false"
                ));
            }
        };
        let check = match *tool {
            "command" => {
                let argv = fields.remove("command").expect("the tool is there");
                let argv = strings("command", &argv).ok().filter(|argv| !argv.is_empty()).ok_or_else(|| {
                    format!("crucible.md declares the check `{name}` with a command that is no list of its words")
                })?;
                let timeout = match fields.remove("timeout") {
                    None => None,
                    Some(seconds) => Some(seconds.as_f64().filter(|seconds| *seconds > 0.0).ok_or_else(|| {
                        format!("crucible.md declares the check `{name}` with a timeout that is no number of seconds above 0")
                    })?),
                };
                Self::Command {
                    argv,
                    timeout,
                    gate,
                }
            }
            "phpstan" => {
                let Some(Value::String(configuration)) = fields.remove("phpstan") else {
                    return Err(format!(
                        "crucible.md declares the check `{name}` with phpstan as no configuration file"
                    ));
                };
                Self::Phpstan {
                    configuration,
                    gate,
                }
            }
            _ => {
                let paths = fields.remove("phpcpd").expect("the tool is there");
                if !strings("phpcpd", &paths).is_ok_and(|paths| !paths.is_empty()) {
                    return Err(format!(
                        "crucible.md declares the check `{name}` with phpcpd as no list of paths"
                    ));
                }
                let clones = fields.remove("clones").and_then(|clones| clones.as_u64()).ok_or_else(|| {
                    format!("crucible.md declares the check `{name}` without `clones`, the clones phpcpd finds today")
                })?;
                let mut settings = Map::new();
                settings.insert("paths".to_owned(), paths);
                for setting in ["preset", "minTokens", "minLines", "exclude"] {
                    if let Some(value) = fields.remove(setting) {
                        settings.insert(setting.to_owned(), value);
                    }
                }
                Self::Phpcpd {
                    settings: Value::Object(settings),
                    clones,
                    gate,
                }
            }
        };
        if let Some(key) = fields.keys().next() {
            return Err(format!(
                "crucible.md declares the check `{name}` with `{key}`, which its tool does not take"
            ));
        }
        Ok(check)
    }
}

/// What the run's header says it declared.
impl fmt::Display for Declared {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts = Vec::new();
        if let Some(bootstrap) = &self.bootstrap {
            parts.push(format!("bootstrap {bootstrap}"));
        }
        if !self.declare.is_empty() {
            parts.push(format!("declares {}", self.declare.join(", ")));
        }
        if !self.source.is_empty() {
            parts.push(format!("source {}", self.source.join(", ")));
        }
        if !self.ini.is_empty() {
            let settings: Vec<String> = self
                .ini
                .iter()
                .map(|(name, value)| format!("{name}={value}"))
                .collect();
            parts.push(format!("ini {}", settings.join(", ")));
        }
        if !self.environment.is_empty() {
            parts.push(format!("environment {}", self.environment.join(", ")));
        }
        if let Some(path) = &self.cache_directory {
            parts.push(format!("cacheDirectory {path}"));
        }
        if let Some(paths) = &self.tests {
            parts.push(format!("tests {}", paths.join(", ")));
        }
        if !self.coverage.is_empty() {
            parts.push(format!("{} coverage targets", self.coverage.len()));
        }
        if !self.checks.is_empty() {
            parts.push(format!("{} checks", self.checks.len()));
        }
        if !self.impact.is_empty() {
            parts.push(format!("{} impact rules", self.impact.len()));
        }
        if let Some(binary) = &self.vitest {
            parts.push(format!(
                "vitest {}",
                binary.as_deref().unwrap_or("node_modules/.bin/vitest")
            ));
        }
        if let Some(js) = &self.js {
            parts.push(format!(
                "js {}",
                js.runner.as_deref().unwrap_or("crucible's runner")
            ));
        }
        if let Some(handler) = &self.browser {
            parts.push(format!("browser {handler}"));
        }
        if !self.plugins.is_empty() {
            parts.push(format!("{} plugins", self.plugins.len()));
        }
        if parts.is_empty() {
            out.write_str("declares nothing")
        } else {
            out.write_str(&parts.join("; "))
        }
    }
}

fn strings(key: &str, value: &Value) -> Result<Vec<String>, String> {
    let list = value
        .as_array()
        .ok_or_else(|| format!("crucible.md declares `{key}` as a list of names"))?;
    list.iter()
        .map(|item| {
            item.as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("crucible.md declares `{key}` as a list of names"))
        })
        .collect()
}

/// The content of each ` ```json ` fence, each fence alone on its line at
/// column 0, as the runner reads its ` ```php ` ones.
fn json_blocks(markdown: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut open: Option<String> = None;
    for line in markdown.lines() {
        match open.as_mut() {
            None if line.trim_end() == "```json" => open = Some(String::new()),
            Some(block) if line.trim_end() == "```" => {
                blocks.push(std::mem::take(block));
                open = None;
            }
            Some(block) => {
                block.push_str(line);
                block.push('\n');
            }
            None => {}
        }
    }
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(markdown: &str) -> Result<Declared, String> {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let directory = std::env::temp_dir().join(format!(
            "crucible-declared-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("tempdir");
        std::fs::write(directory.join("crucible.md"), markdown).expect("write");
        let result = Declared::read_config(&directory, None);
        let _ = std::fs::remove_dir_all(&directory);
        result
    }

    fn declared(json: &str) -> Result<Declared, String> {
        config(&format!("```json\n{json}\n```\n"))
    }

    fn with_frontmatter(yaml: &str) -> Result<Declared, String> {
        config(&format!("---\n{yaml}\n---\n\n# The run\n"))
    }

    #[test]
    fn frontmatter_declares_the_same_run_as_the_json_fence() {
        let config = with_frontmatter(
            r#"cacheDirectory: .temp/cache
tests: [spec, tests]
source:
  - app
  - src
js: {}
checks:
  lint: { command: [npm, run, lint], timeout: 60 }
coverage:
  App: { path: app, min: 90 }
"#,
        )
        .expect("frontmatter");
        assert_eq!(Some(".temp/cache".to_owned()), config.cache_directory);
        assert_eq!(
            Some(vec!["spec".to_owned(), "tests".to_owned()]),
            config.tests
        );
        assert_eq!(vec!["app".to_owned(), "src".to_owned()], config.source);
        assert!(config.js.is_some());
        assert!(config.checks.contains_key("lint"));
        assert!(matches!(
            config.checks.get("lint"),
            Some(Check::Command { gate: false, .. })
        ));
        assert_eq!(90.0, config.coverage["App"].min);
    }

    #[test]
    fn frontmatter_errors_refuse_the_run() {
        assert!(
            with_frontmatter("source: [app\n")
                .expect_err("malformed")
                .contains("frontmatter")
        );
        assert!(with_frontmatter("- app\n- src").is_err());
        let directory =
            std::env::temp_dir().join(format!("crucible-frontmatter-open-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("crucible.md"), "---\nsource: [app]\n").unwrap();
        let error = Declared::read_config(&directory, None).expect_err("open frontmatter");
        let _ = std::fs::remove_dir_all(&directory);
        assert!(error.contains("never closes"), "{error}");
    }

    #[test]
    fn cache_directory_and_tests_paths_are_declared() {
        let config = declared(r#"{"cacheDirectory": ".temp/cache", "tests": ["spec", "tests"]}"#)
            .expect("declared");
        assert_eq!(Some(".temp/cache".to_string()), config.cache_directory);
        assert_eq!(
            Some(vec!["spec".to_string(), "tests".to_string()]),
            config.tests
        );

        let one = declared(r#"{"tests": "spec"}"#).expect("declared");
        assert_eq!(Some(vec!["spec".to_string()]), one.tests);
    }

    #[test]
    fn bad_cache_directory_or_tests_is_refused() {
        assert!(declared(r#"{"cacheDirectory": ""}"#).is_err());
        assert!(declared(r#"{"cacheDirectory": 1}"#).is_err());
        assert!(declared(r#"{"tests": []}"#).is_err());
        assert!(declared(r#"{"tests": [""]}"#).is_err());
    }
}
