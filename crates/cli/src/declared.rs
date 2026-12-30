//! What a run declares, read from the project's `crucible.toml`: the root
//! file, else `tests/crucible.toml`, else `--config FILE`. Nothing is
//! inferred from what the project installs. A project with no config file
//! declares nothing.
//!
//! Shared keys live at the top level (`cacheDirectory`, `tests`, `checks`,
//! `plugins`, `scan`). Side settings live under their own table:
//!
//! - `[php]`: `bootstrap` (the autoloader loaded before each test file),
//!   `declare` (foreign names the runner answers, `phpunit`), `source` (the
//!   project's own folders, which arch rules read), `ini` (PHP settings),
//!   `environment` (files a change to selects every test), `coverage` (targets
//!   by name with `path` and `min`), `impact` (test paths a change selects),
//!   `browser` (`{requestHandler = "...", backend = "playwright"|"cdp"}` plus
//!   optional `executable`, `headed`, `devtools` and `endpoint`).
//! - `[js]`: the JavaScript side's runner (`built-in`, the default, or a name
//!   declared under `[js.runners.<name>]` with `script` and optional `node`),
//!   optional `node`, and its test options (`setupFiles`, `globals`,
//!   `testTimeout`, `hookTimeout`, `environment`, `include`, `exclude`,
//!   `alias`, `define`, the mock reset flags).
//! - `[rust]`: the Rust side's `laravel` and `runners` tables; validated by
//!   the schema here and read by the Rust loader.
//! - `[scan]`: explicit legacy discovery globs: `php` for `.php` files
//!   holding `#[Check]`/`@crucible` inline tests, `js` for standalone
//!   JavaScript test files. Absent means Markdown test documents only.
//!
//! `[checks]` names each check's tool: `command`, `phpstan` or `phpcpd` for
//! the PHP side, `argv` + `format` for the Rust side. `[plugins]` declares
//! process plugins by name.
//!
//! A key crucible does not know refuses the run, so a misspelled declaration
//! never passes as none. The whole file is checked against
//! `crates/rules/schema/config.schema.json` before the run starts.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

use serde_json::{Map, Value};

const KNOWN: &str = "cacheDirectory, tests, scan, php, js, rust, checks, plugins";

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
    /// The JavaScript side's run, when declared.
    pub js: Option<Js>,
    /// The class that answers a page's requests, when the run drives a browser.
    pub browser: Option<String>,
    /// The browser transport: Playwright by default, or native CDP.
    pub browser_backend: BrowserBackend,
    /// A Chromium-based browser executable for the native CDP backend, over CRUCIBLE_CHROME's fallback.
    pub browser_executable: Option<String>,
    /// Run the browser with a visible window instead of headless.
    pub browser_headed: bool,
    /// Open browser developer tools for the page window (implies headed).
    pub browser_devtools: bool,
    /// A remote CDP websocket endpoint to drive instead of starting a browser.
    pub browser_endpoint: Option<String>,
    /// The process plugins, by name (the lib's, `crucible_report::plugins`).
    pub plugins: BTreeMap<String, crucible_report::plugins::Plugin>,
    /// Explicit legacy discovery patterns (`[scan]`).
    pub scan: Scan,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum BrowserBackend {
    #[default]
    Playwright,
    Cdp,
}

/// Explicit legacy discovery patterns (`[scan]` in `crucible.toml`).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Scan {
    /// Glob patterns for `.php` files scanned for inline tests.
    pub php: Vec<String>,
    /// Glob patterns for standalone JavaScript test files.
    pub js: Vec<String>,
}

/// The JavaScript side's run (`js`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Js {
    /// `built-in` or the name of an entry under `runners`.
    pub runner: String,
    /// Named external workers that speak Crucible's protocol.
    pub runners: BTreeMap<String, JsRunner>,
    /// The default `node`; none: `node` on the PATH.
    pub node: Option<String>,
    /// The JavaScript test runner's options (`[js]`), with defaults.
    pub test: JsTest,
}

impl Default for Js {
    fn default() -> Self {
        Self {
            runner: "built-in".to_owned(),
            runners: BTreeMap::new(),
            node: None,
            test: JsTest::default(),
        }
    }
}

/// One named JavaScript worker (`[js.runners.<name>]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsRunner {
    /// Script that speaks `--crucible-worker`, relative to the root.
    pub script: String,
    /// The `node` for this runner; overrides `js.node`.
    pub node: Option<String>,
}

/// The JavaScript test runner's options, all data from `crucible.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsTest {
    pub setup_files: Vec<String>,
    pub globals: bool,
    pub test_timeout: u64,
    pub hook_timeout: u64,
    pub environment: String,
    pub include: Option<Vec<String>>,
    pub exclude: Vec<String>,
    pub alias: BTreeMap<String, String>,
    pub define: BTreeMap<String, String>,
    pub clear_mocks: bool,
    pub reset_mocks: bool,
    pub restore_mocks: bool,
    pub unstub_globals: bool,
    /// The Vite config file the built-in runner reads: none given, Vite finds one in the
    /// root; `""`, none is read; else a path from the root.
    pub vite_config: Option<String>,
}

pub const JS_DEFAULT_TIMEOUT: u64 = 5000;

impl Default for JsTest {
    fn default() -> Self {
        Self {
            setup_files: Vec::new(),
            globals: false,
            test_timeout: JS_DEFAULT_TIMEOUT,
            hook_timeout: JS_DEFAULT_TIMEOUT,
            environment: "node".to_owned(),
            include: None,
            exclude: Vec::new(),
            alias: BTreeMap::new(),
            define: BTreeMap::new(),
            clear_mocks: false,
            reset_mocks: false,
            restore_mocks: false,
            unstub_globals: false,
            vite_config: None,
        }
    }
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
    Phpstan {
        configuration: String,
        memory_limit: Option<String>,
        gate: bool,
    },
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
    /// or `<root>/crucible.toml`, else `<root>/tests/crucible.toml`, when none
    /// is given.
    pub fn read_config(root: &Path, explicit: Option<&Path>) -> Result<Self, String> {
        let Some(value) = crucible_rules::config::load_raw(root, explicit)? else {
            return Ok(Self::default());
        };
        let Value::Object(fields) = value else {
            return Ok(Self::default());
        };
        let raw = Value::Object(fields.clone());
        let declared = Self::parse(fields)?;
        crucible_rules::schema::validate_config(&raw).map_err(|why| {
            format!(
                "crucible.toml does not match the Crucible config schema: {why} — see BREAKING-CHANGES.md"
            )
        })?;
        if let Some(bootstrap) = &declared.bootstrap
            && !root.join(bootstrap).is_file()
        {
            return Err(format!(
                "crucible.toml declares the bootstrap `{bootstrap}`, which is not there"
            ));
        }
        Ok(declared)
    }

    fn parse(fields: Map<String, Value>) -> Result<Self, String> {
        let mut declared = Self::default();
        for (key, value) in fields {
            match key.as_str() {
                "cacheDirectory" => {
                    let Value::String(path) = value else {
                        return Err(
                            "crucible.toml declares `cacheDirectory` as the path of one folder"
                                .to_owned(),
                        );
                    };
                    if path.trim().is_empty() {
                        return Err(
                            "crucible.toml declares `cacheDirectory` as an empty path".to_owned()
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
                            "crucible.toml declares `tests` as one or more test paths".to_owned()
                        );
                    }
                    declared.tests = Some(list);
                }
                "scan" => declared.scan = parse_scan(&value)?,
                "php" => parse_php(&mut declared, &value)?,
                "js" => declared.js = Some(parse_js(&value)?),
                "checks" => {
                    let Value::Object(checks) = value else {
                        return Err(
                            "crucible.toml declares `checks` as an object of checks by name"
                                .to_owned(),
                        );
                    };
                    for (name, check) in checks {
                        let Value::Object(fields) = check else {
                            return Err(format!(
                                "crucible.toml declares the check `{name}` as no object"
                            ));
                        };
                        // A Rust-side check (`argv`/`format`) lives in the same
                        // `checks` table; the Rust loader reads it.
                        if fields.contains_key("argv")
                            && !fields
                                .keys()
                                .any(|key| matches!(key.as_str(), "command" | "phpstan" | "phpcpd"))
                        {
                            continue;
                        }
                        declared
                            .checks
                            .insert(name.clone(), Check::parse(&name, fields)?);
                    }
                }
                "plugins" => {
                    let Value::Object(plugins) = value else {
                        return Err(
                            "crucible.toml declares `plugins` as an object of plugins by name"
                                .to_owned(),
                        );
                    };
                    let mut specs = Vec::new();
                    for (name, spec) in plugins {
                        let spec = serde_json::from_value(spec).map_err(|e| {
                            format!("crucible.toml declares the plugin `{name}` as no plugin: {e}")
                        })?;
                        specs.push((name, spec));
                    }
                    declared.plugins = crucible_report::plugins::configure(specs)
                        .map_err(|e| format!("crucible.toml: {e}"))?;
                }
                // The Rust side's tables share this file; the schema validates
                // them and the Rust loader reads them.
                "rust" => {}
                "bootstrap" | "declare" | "source" | "ini" | "environment" | "coverage"
                | "impact" | "browser" => {
                    return Err(format!(
                        "crucible.toml declares `{key}` at the top level; it moved under `[php]` — see BREAKING-CHANGES.md"
                    ));
                }
                "laravel" | "runners" => {
                    return Err(format!(
                        "crucible.toml declares `{key}` at the top level; it moved under `[rust]` — see BREAKING-CHANGES.md"
                    ));
                }
                "compat" => {
                    return Err(
                        "crucible.toml declares `compat`; it was replaced by `[scan]` with php/js glob patterns — see BREAKING-CHANGES.md"
                            .to_owned(),
                    );
                }
                "typeTests" => {
                    return Err(
                        "crucible.toml declares `typeTests`, which was removed: `types` fences self-select"
                            .to_owned(),
                    );
                }
                "vitest" => {
                    return Err(
                        "crucible.toml declares `vitest`, which crucible does not know: declare `[js]`"
                            .to_owned(),
                    );
                }
                _ => {
                    return Err(format!(
                        "crucible.toml declares `{key}`, which crucible does not know: it knows {KNOWN}"
                    ));
                }
            }
        }
        Ok(declared)
    }
}

fn parse_scan(value: &Value) -> Result<Scan, String> {
    let Value::Object(fields) = value else {
        return Err("crucible.toml declares `scan` as a table of php/js glob patterns".to_owned());
    };
    let mut scan = Scan::default();
    for (name, given) in fields {
        match name.as_str() {
            "php" | "js" => {
                let list = strings(&format!("scan.{name}"), given)?;
                if list.iter().any(|pattern| pattern.trim().is_empty()) {
                    return Err(format!(
                        "crucible.toml declares `scan.{name}` with an empty pattern"
                    ));
                }
                if name == "php" {
                    scan.php = list;
                } else {
                    scan.js = list;
                }
            }
            unknown => {
                return Err(format!(
                    "crucible.toml declares `scan.{unknown}`, which crucible does not know: it knows php, js"
                ));
            }
        }
    }
    Ok(scan)
}

fn parse_php(declared: &mut Declared, value: &Value) -> Result<(), String> {
    let Value::Object(fields) = value else {
        return Err("crucible.toml declares `php` as a table of PHP settings".to_owned());
    };
    for (key, value) in fields {
        match key.as_str() {
            "bootstrap" => {
                let Value::String(path) = value else {
                    return Err(
                        "crucible.toml declares `php.bootstrap` as the path of one PHP file"
                            .to_owned(),
                    );
                };
                declared.bootstrap = Some(path.clone());
            }
            "declare" => declared.declare = strings("php.declare", value)?,
            "source" => declared.source = strings("php.source", value)?,
            "ini" => {
                let Value::Object(settings) = value else {
                    return Err(
                        "crucible.toml declares `php.ini` as an object of PHP settings".to_owned(),
                    );
                };
                for (name, setting) in settings {
                    let setting = match setting {
                        Value::String(text) => text.clone(),
                        Value::Number(number) => number.to_string(),
                        Value::Bool(on) => if *on { "1" } else { "0" }.to_owned(),
                        _ => {
                            return Err(format!(
                                "crucible.toml declares php.ini `{name}` as neither text, number nor true/false"
                            ));
                        }
                    };
                    declared.ini.insert(name.clone(), setting);
                }
            }
            "environment" => declared.environment = strings("php.environment", value)?,
            "coverage" => {
                let Value::Object(targets) = value else {
                    return Err(
                        "crucible.toml declares `php.coverage` as an object of targets by name"
                            .to_owned(),
                    );
                };
                for (name, target) in targets {
                    let path = target.get("path").and_then(Value::as_str);
                    let min = target.get("min").and_then(Value::as_f64);
                    let (Some(path), Some(min)) = (path, min) else {
                        return Err(format!(
                            "crucible.toml declares the coverage target `{name}` without both a `path` and a `min`"
                        ));
                    };
                    if !(0.0..=100.0).contains(&min) {
                        return Err(format!(
                            "crucible.toml declares the coverage target `{name}` with a min outside 0 to 100"
                        ));
                    }
                    declared.coverage.insert(
                        name.clone(),
                        Target {
                            path: path.trim_end_matches('/').to_owned(),
                            min,
                        },
                    );
                }
            }
            "impact" => {
                let Value::Object(rules) = value else {
                    return Err("crucible.toml declares `php.impact` as an object of test paths by the folder a change is under".to_owned());
                };
                for (from, to) in rules {
                    let paths = strings(&format!("php.impact {from}"), to)?;
                    if paths.is_empty() {
                        return Err(format!(
                            "crucible.toml declares the impact of `{from}` as no test path"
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
            "browser" => {
                let handler = match value {
                    Value::Object(fields)
                        if fields.keys().all(|key| {
                            matches!(
                                key.as_str(),
                                "requestHandler"
                                    | "backend"
                                    | "executable"
                                    | "headed"
                                    | "devtools"
                                    | "endpoint"
                            )
                        }) =>
                    {
                        fields.get("requestHandler").and_then(Value::as_str)
                    }
                    _ => None,
                };
                let Some(handler) = handler.filter(|handler| !handler.is_empty()) else {
                    return Err("crucible.toml declares `php.browser` as {\"requestHandler\": the class that answers a page's requests}".to_owned());
                };
                declared.browser = Some(handler.to_owned());
                if let Some(backend) = value.get("backend") {
                    declared.browser_backend = match backend.as_str() {
                        Some("playwright") => BrowserBackend::Playwright,
                        Some("cdp") => BrowserBackend::Cdp,
                        _ => return Err("crucible.toml declares `php.browser.backend` as \"playwright\" or \"cdp\"".to_owned()),
                    };
                }
                if let Some(executable) = value.get("executable") {
                    match executable.as_str() {
                        Some(path) if !path.is_empty() => {
                            declared.browser_executable = Some(path.to_owned());
                        }
                        _ => return Err("crucible.toml declares `php.browser.executable` as a non-empty path to a Chromium-based browser".to_owned()),
                    }
                }
                if let Some(headed) = value.get("headed") {
                    declared.browser_headed = headed
                        .as_bool()
                        .ok_or("crucible.toml declares `php.browser.headed` as true or false")?;
                }
                if let Some(devtools) = value.get("devtools") {
                    declared.browser_devtools = devtools
                        .as_bool()
                        .ok_or("crucible.toml declares `php.browser.devtools` as true or false")?;
                }
                if let Some(endpoint) = value.get("endpoint") {
                    match endpoint.as_str() {
                        Some(url) if !url.is_empty() => {
                            declared.browser_endpoint = Some(url.to_owned());
                        }
                        _ => return Err("crucible.toml declares `php.browser.endpoint` as a non-empty ws:// or wss:// URL".to_owned()),
                    }
                }
            }
            unknown => {
                return Err(format!(
                    "crucible.toml declares `php.{unknown}`, which crucible does not know: it knows bootstrap, declare, source, ini, environment, coverage, impact, browser"
                ));
            }
        }
    }
    Ok(())
}

fn parse_js(value: &Value) -> Result<Js, String> {
    let Value::Object(fields) = value else {
        return Err("crucible.toml declares `js` as a table of runner and test options".to_owned());
    };
    let mut js = Js::default();
    for (field, given) in fields {
        match field.as_str() {
            "runner" | "node" => {
                let text = given
                    .as_str()
                    .filter(|text| !text.is_empty())
                    .map(str::to_owned)
                    .ok_or_else(|| {
                        format!("crucible.toml declares `js.{field}` as a non-empty string")
                    })?;
                if field == "runner" {
                    js.runner = text;
                } else {
                    js.node = Some(text);
                }
            }
            "runners" => {
                let Value::Object(table) = given else {
                    return Err(
                        "crucible.toml declares `js.runners` as a table of named runners"
                            .to_owned(),
                    );
                };
                for (name, spec) in table {
                    if name.trim().is_empty() {
                        return Err(
                            "crucible.toml declares `js.runners` with an empty name".to_owned()
                        );
                    }
                    if name == "built-in" {
                        return Err(
                            "crucible.toml declares `js.runners.built-in`; `built-in` is reserved for Crucible's runner"
                                .to_owned(),
                        );
                    }
                    let Value::Object(fields) = spec else {
                        return Err(format!(
                            "crucible.toml declares `js.runners.{name}` as a table with script and optional node"
                        ));
                    };
                    let mut script = None;
                    let mut node = None;
                    for (field, given) in fields {
                        match field.as_str() {
                            "script" | "node" => {
                                let text = given
                                    .as_str()
                                    .filter(|text| !text.is_empty())
                                    .map(str::to_owned)
                                    .ok_or_else(|| {
                                        format!(
                                            "crucible.toml declares `js.runners.{name}.{field}` as a non-empty string"
                                        )
                                    })?;
                                if field == "script" {
                                    script = Some(text);
                                } else {
                                    node = Some(text);
                                }
                            }
                            unknown => {
                                return Err(format!(
                                    "crucible.toml declares `js.runners.{name}.{unknown}`, which crucible does not know: it knows script, node"
                                ));
                            }
                        }
                    }
                    let Some(script) = script else {
                        return Err(format!(
                            "crucible.toml declares `js.runners.{name}` without `script`"
                        ));
                    };
                    js.runners.insert(name.clone(), JsRunner { script, node });
                }
            }
            "setupFiles" => js.test.setup_files = js_paths("setupFiles", given)?,
            "include" => js.test.include = Some(js_paths("include", given)?),
            "exclude" => js.test.exclude = js_paths("exclude", given)?,
            "globals" => js.test.globals = js_bool(field, given)?,
            "clearMocks" => js.test.clear_mocks = js_bool(field, given)?,
            "resetMocks" => js.test.reset_mocks = js_bool(field, given)?,
            "restoreMocks" => js.test.restore_mocks = js_bool(field, given)?,
            "unstubGlobals" => js.test.unstub_globals = js_bool(field, given)?,
            "viteConfig" => {
                let path = given.as_str().ok_or_else(|| {
                    "crucible.toml declares `js.viteConfig` as a path, or \"\" for none".to_owned()
                })?;
                js.test.vite_config = Some(path.to_owned());
            }
            "testTimeout" => js.test.test_timeout = js_timeout(field, given)?,
            "hookTimeout" => js.test.hook_timeout = js_timeout(field, given)?,
            "environment" => {
                let environment = given
                    .as_str()
                    .filter(|text| matches!(*text, "node" | "jsdom"))
                    .ok_or_else(|| {
                        "crucible.toml declares `js.environment` as `node` or `jsdom`".to_owned()
                    })?;
                js.test.environment = environment.to_owned();
            }
            "alias" | "define" => {
                let Value::Object(map) = given else {
                    return Err(format!(
                        "crucible.toml declares `js.{field}` as a table of strings"
                    ));
                };
                let mut out = BTreeMap::new();
                for (name, value) in map {
                    if name.trim().is_empty() {
                        return Err(format!(
                            "crucible.toml declares `js.{field}` with an empty name"
                        ));
                    }
                    let Some(text) = value.as_str() else {
                        return Err(format!(
                            "crucible.toml declares `js.{field}.{name}` as a string"
                        ));
                    };
                    out.insert(name.clone(), text.to_owned());
                }
                if field == "alias" {
                    js.test.alias = out;
                } else {
                    js.test.define = out;
                }
            }
            unknown => {
                return Err(format!(
                    "crucible.toml declares `js.{unknown}`, which crucible does not know: it knows runner, runners, node, setupFiles, globals, testTimeout, hookTimeout, environment, include, exclude, alias, define, clearMocks, resetMocks, restoreMocks, unstubGlobals, viteConfig"
                ));
            }
        }
    }
    if js.runner != "built-in" && !js.runners.contains_key(&js.runner) {
        let mut known = vec!["built-in".to_owned()];
        known.extend(js.runners.keys().cloned());
        return Err(format!(
            "crucible.toml declares `js.runner = \"{}\"`, which names no [js.runners.<name>] (known: {}) — see BREAKING-CHANGES.md",
            js.runner,
            known.join(", ")
        ));
    }
    Ok(js)
}

/// PHPStan's own accepted form for `--memory-limit`: an integer with an optional K/M/G suffix.
fn memory_limit_is_valid(limit: &str) -> bool {
    let bytes = limit.as_bytes();
    let end = match bytes.last() {
        Some(b'k' | b'K' | b'm' | b'M' | b'g' | b'G') => bytes.len() - 1,
        _ => bytes.len(),
    };
    let digits = &bytes[..end];
    let digits = match digits.first() {
        Some(b'-') => &digits[1..],
        _ => digits,
    };

    !digits.is_empty() && digits.iter().all(u8::is_ascii_digit)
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
                "crucible.toml declares the check `{name}` with {} tools; a check names one: {}",
                tools.len(),
                Self::TOOLS
            ));
        };
        let gate = match fields.remove("gate") {
            None => *tool == "phpstan",
            Some(Value::Bool(on)) => on,
            Some(_) => {
                return Err(format!(
                    "crucible.toml declares the check `{name}` with `gate` as neither true nor false"
                ));
            }
        };
        let check = match *tool {
            "command" => {
                let argv = fields.remove("command").expect("the tool is there");
                let argv = strings("command", &argv).ok().filter(|argv| !argv.is_empty()).ok_or_else(|| {
                    format!("crucible.toml declares the check `{name}` with a command that is no list of its words")
                })?;
                let timeout = match fields.remove("timeout") {
                    None => None,
                    Some(seconds) => Some(seconds.as_f64().filter(|seconds| *seconds > 0.0).ok_or_else(|| {
                        format!("crucible.toml declares the check `{name}` with a timeout that is no number of seconds above 0")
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
                        "crucible.toml declares the check `{name}` with phpstan as no configuration file"
                    ));
                };
                let memory_limit = match fields.remove("memoryLimit") {
                    None => None,
                    Some(Value::String(limit)) if memory_limit_is_valid(&limit) => Some(limit),
                    Some(_) => {
                        return Err(format!(
                            "crucible.toml declares the check `{name}` with `memoryLimit` that is not a PHP memory limit such as 1G"
                        ));
                    }
                };
                Self::Phpstan {
                    configuration,
                    memory_limit,
                    gate,
                }
            }
            _ => {
                let paths = fields.remove("phpcpd").expect("the tool is there");
                if !strings("phpcpd", &paths).is_ok_and(|paths| !paths.is_empty()) {
                    return Err(format!(
                        "crucible.toml declares the check `{name}` with phpcpd as no list of paths"
                    ));
                }
                let clones = fields.remove("clones").and_then(|clones| clones.as_u64()).ok_or_else(|| {
                    format!("crucible.toml declares the check `{name}` without `clones`, the clones phpcpd finds today")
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
                "crucible.toml declares the check `{name}` with `{key}`, which its tool does not take"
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
        if let Some(js) = &self.js {
            parts.push(format!(
                "js {}",
                if js.runner == "built-in" {
                    "crucible's runner"
                } else {
                    &js.runner
                }
            ));
        }
        if let Some(handler) = &self.browser {
            parts.push(format!("browser {handler}"));
        }
        if !self.plugins.is_empty() {
            parts.push(format!("{} plugins", self.plugins.len()));
        }
        if !self.scan.php.is_empty() {
            parts.push(format!("scan php {}", self.scan.php.join(", ")));
        }
        if !self.scan.js.is_empty() {
            parts.push(format!("scan js {}", self.scan.js.join(", ")));
        }
        if parts.is_empty() {
            out.write_str("declares nothing")
        } else {
            out.write_str(&parts.join("; "))
        }
    }
}

fn js_bool(field: &str, value: &Value) -> Result<bool, String> {
    value
        .as_bool()
        .ok_or_else(|| format!("crucible.toml declares `js.{field}` as neither true nor false"))
}

fn js_timeout(field: &str, value: &Value) -> Result<u64, String> {
    value
        .as_u64()
        .filter(|seconds| *seconds > 0)
        .ok_or_else(|| {
            format!("crucible.toml declares `js.{field}` as no positive number of milliseconds")
        })
}

fn js_paths(field: &str, value: &Value) -> Result<Vec<String>, String> {
    let list = match value {
        Value::String(path) => vec![path.clone()],
        Value::Array(_) => strings(field, value)?,
        _ => {
            return Err(format!(
                "crucible.toml declares `js.{field}` as one path or a list of paths"
            ));
        }
    };
    if list.iter().any(|path| path.trim().is_empty()) {
        return Err(format!(
            "crucible.toml declares `js.{field}` with an empty path"
        ));
    }
    Ok(list)
}

fn strings(key: &str, value: &Value) -> Result<Vec<String>, String> {
    let list = value
        .as_array()
        .ok_or_else(|| format!("crucible.toml declares `{key}` as a list of names"))?;
    list.iter()
        .map(|item| {
            item.as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("crucible.toml declares `{key}` as a list of names"))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(toml: &str) -> Result<Declared, String> {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let directory = std::env::temp_dir().join(format!(
            "crucible-declared-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("tempdir");
        std::fs::write(directory.join("crucible.toml"), toml).expect("write");
        let result = Declared::read_config(&directory, None);
        let _ = std::fs::remove_dir_all(&directory);
        result
    }

    fn declared(toml: &str) -> Result<Declared, String> {
        config(toml)
    }

    #[test]
    fn browser_backend_defaults_to_playwright_and_accepts_cdp() {
        let default = declared("[php.browser]\nrequestHandler = 'Handler'\n").unwrap();
        assert_eq!(default.browser_backend, BrowserBackend::Playwright);
        let cdp = declared(
            "[php.browser]\nrequestHandler = 'Handler'\nbackend = 'cdp'\nexecutable = '/opt/chrome'\nheaded = true\ndevtools = true\nendpoint = 'ws://127.0.0.1:9222/devtools/browser/x'\n",
        )
        .unwrap();
        assert_eq!(cdp.browser_backend, BrowserBackend::Cdp);
        assert_eq!(cdp.browser_executable.as_deref(), Some("/opt/chrome"));
        assert!(cdp.browser_headed);
        assert!(cdp.browser_devtools);
        assert_eq!(
            cdp.browser_endpoint.as_deref(),
            Some("ws://127.0.0.1:9222/devtools/browser/x")
        );
        assert!(
            declared("[php.browser]\nrequestHandler = 'Handler'\nbackend = 'unknown'\n").is_err()
        );
        assert!(declared("[php.browser]\nrequestHandler = 'Handler'\nexecutable = ''\n").is_err());
        assert!(declared("[php.browser]\nrequestHandler = 'Handler'\nheaded = 'yes'\n").is_err());
        assert!(declared("[php.browser]\nrequestHandler = 'Handler'\nendpoint = ''\n").is_err());
    }

    #[test]
    fn toml_declares_the_run() {
        let config = config(
            r#"cacheDirectory = ".temp/cache"
tests = ["spec", "tests"]
js = {}

[php]
source = ["app", "src"]

[checks.lint]
command = ["npm", "run", "lint"]
timeout = 60

[php.coverage.App]
path = "app"
min = 90
"#,
        )
        .expect("toml");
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
    fn a_phpstan_check_takes_an_optional_memory_limit() {
        let parsed = config(
            r#"[checks.stan]
phpstan = "phpstan.neon"
memoryLimit = "1G"
"#,
        )
        .expect("memoryLimit");
        assert!(matches!(
            parsed.checks.get("stan"),
            Some(Check::Phpstan {
                configuration,
                memory_limit: Some(limit),
                ..
            }) if configuration == "phpstan.neon" && limit == "1G"
        ));

        let err = config(
            r#"[checks.stan]
phpstan = "phpstan.neon"
memoryLimit = "lots"
"#,
        )
        .expect_err("bad memoryLimit");
        assert!(err.contains("`memoryLimit`"), "{err}");
    }

    #[test]
    fn tests_crucible_toml_and_explicit_config_are_read() {
        let directory =
            std::env::temp_dir().join(format!("crucible-declared-fallback-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(directory.join("tests")).unwrap();
        std::fs::write(
            directory.join("tests/crucible.toml"),
            "[php]\nsource = [\"src\"]\n",
        )
        .unwrap();
        let config = Declared::read_config(&directory, None).expect("tests file");
        assert_eq!(vec!["src".to_owned()], config.source);
        std::fs::write(directory.join("ci.toml"), "[php]\nsource = [\"app\"]\n").unwrap();
        let explicit =
            Declared::read_config(&directory, Some(Path::new("ci.toml"))).expect("explicit");
        assert_eq!(vec!["app".to_owned()], explicit.source);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn malformed_toml_refuses_the_run() {
        assert!(
            config("source = [app\n")
                .expect_err("malformed")
                .contains("not valid TOML")
        );
        assert!(config("source = \"app\"\n").is_err());
    }

    #[test]
    fn root_crucible_md_is_not_a_config() {
        let directory =
            std::env::temp_dir().join(format!("crucible-declared-old-top-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(
            directory.join("crucible.md"),
            "---\nsource: [app]\n---\n\n```json\n{\"source\": [\"app\"]}\n```\n",
        )
        .unwrap();
        let config = Declared::read_config(&directory, None).expect("defaults");
        assert!(config.source.is_empty());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn js_test_options_default_and_validate() {
        let config = declared("js = {}\n").expect("js");
        let js = config.js.expect("js declared");
        assert_eq!(JsTest::default(), js.test);
        assert!(!js.test.globals);
        assert_eq!(5000, js.test.test_timeout);
        assert_eq!("node", js.test.environment);

        let config = declared(
            r#"
[js]
runner = "tools"
node = "node"
setupFiles = ["tests/setup.mjs"]
globals = true
testTimeout = 100
hookTimeout = 200
environment = "jsdom"
include = ["tests/**/*.test.mjs"]
exclude = ["tests/fixtures/**"]
clearMocks = true
resetMocks = true
restoreMocks = true
unstubGlobals = true
viteConfig = "tests/vite.config.js"
alias = { "@" = "./src" }
define = { __PROBE__ = "\"defined\"" }

[js.runners.tools]
script = "scripts/runner.mjs"
"#,
        )
        .expect("js options");
        let js = config.js.expect("js declared");
        assert_eq!("tools", js.runner);
        assert_eq!(
            "scripts/runner.mjs",
            js.runners.get("tools").expect("named runner").script
        );
        assert_eq!(vec!["tests/setup.mjs".to_owned()], js.test.setup_files);
        assert!(js.test.globals);
        assert_eq!(100, js.test.test_timeout);
        assert_eq!(200, js.test.hook_timeout);
        assert_eq!("jsdom", js.test.environment);
        assert_eq!(
            Some(vec!["tests/**/*.test.mjs".to_owned()]),
            js.test.include
        );
        assert_eq!(vec!["tests/fixtures/**".to_owned()], js.test.exclude);
        assert_eq!("./src", js.test.alias["@"]);
        assert_eq!("\"defined\"", js.test.define["__PROBE__"]);
        assert!(js.test.clear_mocks && js.test.reset_mocks);
        assert!(js.test.restore_mocks && js.test.unstub_globals);
        assert_eq!(Some("tests/vite.config.js".to_owned()), js.test.vite_config);

        assert!(declared("[js]\nunknown = true\n").is_err());
        assert!(declared("[js]\nviteConfig = 1\n").is_err());
        assert_eq!(
            Some(String::new()),
            declared("[js]\nviteConfig = \"\"\n")
                .expect("none")
                .js
                .expect("js")
                .test
                .vite_config
        );
        assert!(declared("[js]\nglobals = \"yes\"\n").is_err());
        assert!(declared("[js]\ntestTimeout = 0\n").is_err());
        assert!(declared("[js]\nenvironment = \"browser\"\n").is_err());
        assert!(declared("[js]\ninclude = [\"\"]\n").is_err());
        assert!(declared("[js]\nalias = { a = 1 }\n").is_err());
        assert!(declared("[js]\nrunner = \"tools\"\n").is_err());
        assert!(
            declared("[js]\nrunner = \"scripts/runner.mjs\"\n")
                .expect_err("old path runner")
                .contains("BREAKING-CHANGES.md")
        );
        assert!(declared("[js.runners.built-in]\nscript = \"x.mjs\"\n").is_err());
        assert!(declared("[js.runners.x]\nnode = \"node\"\n").is_err());
    }

    #[test]
    fn scan_patterns_default_empty_and_must_be_string_lists() {
        let defaults = declared("[php]\nsource = [\"app\"]\n").expect("defaults");
        assert!(defaults.scan.php.is_empty());
        assert!(defaults.scan.js.is_empty());

        let on = declared(
            "[php]\nsource = [\"app\"]\n[scan]\nphp = [\"app/**/*.php\"]\njs = [\"**/*.test.*\", \"**/*.spec.*\"]\n",
        )
        .expect("scan");
        assert_eq!(vec!["app/**/*.php".to_owned()], on.scan.php);
        assert_eq!(
            vec!["**/*.test.*".to_owned(), "**/*.spec.*".to_owned()],
            on.scan.js
        );
        let header = on.to_string();
        assert!(header.contains("scan php app/**/*.php"), "{header}");
        assert!(
            header.contains("scan js **/*.test.*, **/*.spec.*"),
            "{header}"
        );

        assert!(declared("[scan]\nphp = \"app/**/*.php\"\n").is_err());
        assert!(declared("[scan]\nunknown = true\n").is_err());
    }

    #[test]
    fn cache_directory_and_tests_paths_are_declared() {
        let config = declared("cacheDirectory = \".temp/cache\"\ntests = [\"spec\", \"tests\"]\n")
            .expect("declared");
        assert_eq!(Some(".temp/cache".to_string()), config.cache_directory);
        assert_eq!(
            Some(vec!["spec".to_string(), "tests".to_string()]),
            config.tests
        );

        let one = declared("tests = \"spec\"\n").expect("declared");
        assert_eq!(Some(vec!["spec".to_string()]), one.tests);
    }

    #[test]
    fn bad_cache_directory_or_tests_is_refused() {
        assert!(declared("cacheDirectory = \"\"\n").is_err());
        assert!(declared("cacheDirectory = 1\n").is_err());
        assert!(declared("tests = []\n").is_err());
        assert!(declared("tests = [\"\"]\n").is_err());
    }
}
