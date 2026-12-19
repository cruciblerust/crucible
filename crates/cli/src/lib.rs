//! crucible's PHP side: runs a PHP project's `.crucible.md` tests and reports.
//!
//! ```text
//! crucible [--root DIR] [--php BIN] [--jobs N] [--events FILE]
//!           [--filter PATTERN] [--changed[=REF]] [--related FILE]... [--coverage]
//!           [--observe-types] [--teamcity] [--testdox] [--testdox-text FILE]
//!           [--testdox-html FILE] [--testdox-summary FILE] [--log-otr FILE]
//!           [--format FORMAT] [--report FORMAT=PATH]... [--order-by ORDER]
//!           [--random-order-seed N] [--subscriber NAME]... [--view NAME] [PATH ...]
//! ```
//!
//! `--filter` runs the tests whose id matches (`runner/src/Filter.php`);
//! `--changed` and `--related` run the files that reach a change (`select`);
//! `--coverage` records the lines each test runs and judges the declared
//! targets (`coverage`); `--observe-types` records the types each source
//! function is called with and returns, and holds them to its phpdocs
//! (`observe`). The checks the root `crucible.md` declares run before the
//! tests, in every run (`checks`). A run that declares a browser drives
//! Chromium for the tests that visit a page, each page served from its
//! test's own process (`browser`). What crucible keeps between runs lives
//! in `.crucible.cache` under the root.
//!
//! Each test file runs in a `php` of its own, as many at once as `--jobs`
//! (the machine's cores by default), the largest files first. A file that
//! calls `alone()` runs while no other file does (`Gate`). The root is
//! the project folder (the working folder by default); PATH is a test file
//! or a folder under it (`tests` by default). A folder inside the declared
//! `source` also gives its `.php` files that carry tests inside them, in
//! Crucible's inline dialect (`runner/src/Inline.php`). A project with
//! `vendor/autoload.php` has it loaded before each file.
//!
//! The report says each check first, then names every test that did not
//! pass or skip, with its message, then the counts. `--events FILE` writes the whole run as one event
//! stream. The exit code is the rules': 0 when nothing the rules call a
//! defect happened, 1 when one did or a file did not load, 2 when the run
//! could not start.

use std::collections::{BTreeMap, VecDeque};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{ExitCode, Stdio};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

mod browser;
mod cache;
mod checks;
mod coverage;
mod declared;
mod js;
mod observe;
pub mod one;
mod order;
mod paths;
mod plugins;
mod readers;
mod run_report;
mod select;
mod vitest;
mod watch;
use declared::Declared;
use watch::Watch;

use crucible_events::{Frame, Writer};
use crucible_php::{Asked, Declarations, Runner, discover};
use crucible_rules::rules;
use serde_json::{Map, Value};

const USAGE: &str = "usage: cargo-crucible [--root DIR] [--php BIN] [--jobs N] [--events FILE] [--filter PATTERN] \
                     [--changed[=REF]] [--related FILE]... [--coverage] [--observe-types] \
                     [--teamcity] [--testdox] [--testdox-text FILE] [--testdox-html FILE] \
                     [--testdox-summary FILE] [--log-otr FILE] [--format FORMAT] \
                     [--report FORMAT=PATH]... [--order-by ORDER] [--random-order-seed N] \
                     [--subscriber NAME]... [--view NAME] [--config FILE] [--no-config] [PATH ...]";

/// What crucible keeps between runs, under the root.
const CACHE: &str = ".crucible.cache";

struct Options {
    root: PathBuf,
    php: String,
    jobs: usize,
    events: Option<PathBuf>,
    filter: Option<String>,
    changed: Option<String>,
    related: Vec<PathBuf>,
    coverage: bool,
    observe: bool,
    /// The lib's readers the command line asks for (`readers`).
    readers: readers::Asked,
    /// The run reports it asks for (`run_report`).
    report: run_report::Asked,
    /// The order the files run in (`order`).
    order: order::Asked,
    /// The plugins it feeds the run (`plugins`).
    plugins: plugins::Asked,
    paths: Vec<PathBuf>,
    config: Option<PathBuf>,
    no_config: bool,
}

/// What every runner of the run is asked, beside the declarations.
struct Asks {
    filter: Option<String>,
    /// The folder the runners write their coverage to.
    coverage: Option<PathBuf>,
    /// The folder the runners write the types they observed to.
    observe: Option<PathBuf>,
    /// The PHP settings that load the coverage driver.
    driver: Vec<(String, String)>,
    /// The run's browser, when it declares one.
    browsers: Option<Arc<browser::Browsers>>,
}

/// What a worker tells the main thread.
enum Message {
    /// An event a runner wrote.
    Event(Frame),
    /// A line on a runner's stdout that is no event.
    Stray { file: String, line: String },
    /// A runner ended: its exit code (none when it could not start or was
    /// killed by a signal) and what it wrote to stderr.
    Ended {
        file: String,
        code: Option<i32>,
        stderr: String,
    },
}

/// The PHP side's command: what `crucible` runs in a PHP project.
pub fn main() -> ExitCode {
    match run() {
        Ok(code) => ExitCode::from(code),
        Err(why) => {
            eprintln!("crucible: {why}");
            ExitCode::from(2)
        }
    }
}

fn run() -> Result<u8, String> {
    let options = parse(std::env::args().skip(1))?;
    let started = Instant::now();

    let declared = Arc::new(if options.no_config {
        Declared::default()
    } else {
        Declared::read_config(&options.root, options.config.as_deref())?
    });
    run_report::refuse_unknown(&options.report, &declared.plugins)?;
    let source: Vec<&str> = declared.source.iter().map(String::as_str).collect();
    let configured_paths = if options.paths.is_empty() {
        declared
            .tests
            .clone()
            .map(|paths| paths.into_iter().map(PathBuf::from).collect::<Vec<_>>())
            .unwrap_or_else(|| vec![PathBuf::from("tests")])
    } else {
        options.paths.clone()
    };
    // The paths that reach Vitest's tests are Vitest's too; a Vitest test file is its alone.
    let mut paths = configured_paths.clone();
    let mut vitest_paths = Vec::new();
    if declared.vitest.is_some() {
        for path in &configured_paths {
            if vitest::holds_tests(&options.root, path) {
                vitest_paths.push(path.to_string_lossy().into_owned());
            }
        }
        paths.retain(|path| {
            !(options.root.join(path).is_file() && vitest::is_test_file(&path.to_string_lossy()))
        });
    }
    let mut vitest_scope = (!vitest_paths.is_empty()).then_some(vitest::Scope::Run(vitest_paths));
    // The JavaScript side's files, under the same paths; a JavaScript test file is its alone.
    let mut js_files = Vec::new();
    if declared.js.is_some() {
        for path in &configured_paths {
            js::collect(&options.root, path, &mut js_files);
        }
        js_files.sort();
        js_files.dedup();
        // A script named as a path is the JavaScript side's, test file or not
        // (a helper, a setup file): never a PHP test file.
        paths.retain(|path| {
            !(options.root.join(path).is_file() && crucible_js::is_script(&path.to_string_lossy()))
        });
    }
    let mut files = if paths.is_empty() {
        Vec::new()
    } else {
        discover(&options.root, &paths, &source).map_err(|e| e.to_string())?
    };
    if files.is_empty() && vitest_scope.is_none() && js_files.is_empty() {
        return Err(format!(
            "no test file under the paths given: no *{}, and no source file with tests inside it",
            crucible_php::SUFFIX
        ));
    }
    if !files.is_empty() {
        crucible_php::php_version(&options.php)?;
    }
    if !js_files.is_empty() {
        let node = declared
            .js
            .as_ref()
            .and_then(|js| js.node.as_deref())
            .unwrap_or("node");
        crucible_js::node_version(node)?;
    }
    // The run's own text: stdout, or stderr when stdout is a report's.
    let mut human: Box<dyn Write> = if options.report.machine() {
        Box::new(io::stderr())
    } else {
        Box::new(io::stdout())
    };
    let say = |human: &mut Box<dyn Write>, line: &str| -> Result<(), String> {
        writeln!(human, "{line}").map_err(|e| e.to_string())
    };
    say(&mut human, &format!("crucible: {declared}"))?;
    let runner = Runner::install(&std::env::temp_dir()).map_err(|e| format!("the runner: {e}"))?;
    let bootstrap = declared
        .bootstrap
        .as_ref()
        .map(|path| options.root.join(path));
    let cache = match declared.cache_directory.as_deref().unwrap_or(CACHE) {
        path if Path::new(path).is_absolute() => PathBuf::from(path),
        path => options.root.join(path),
    };
    fs::create_dir_all(&cache).map_err(|e| format!("{}: {e}", cache.display()))?;
    if let Some(note) = cache::claim(&cache)? {
        say(&mut human, &format!("crucible: {note}"))?;
    }
    let mut history = order::load(&cache);

    let checked = checks::run(
        &declared.checks,
        &runner,
        &options.php,
        &options.root,
        bootstrap.as_deref(),
    );
    checks::report(&mut human, &checked).map_err(|e| e.to_string())?;
    let mut steps: Vec<_> = checked.iter().map(run_report::check).collect();
    let checks_failed = u8::from(checked.iter().any(|check| check.outcome != "pass"));

    if options.changed.is_some() || !options.related.is_empty() {
        let mut change = match &options.changed {
            Some(reference) => select::changed(&options.root, reference)?,
            None => select::Change::default(),
        };
        let named = select::related(&options.root, &options.related);
        change.files.extend(named.files);
        change.deleted.extend(named.deleted);
        change.outside += named.outside;
        let selection = select::select(
            &runner,
            &options.php,
            &options.root,
            &declared,
            &cache,
            &files,
            &change,
        )?;
        // The PHP selection's notes, when the run has PHP files to select.
        if !files.is_empty() {
            for note in &selection.notes {
                say(&mut human, &format!("crucible: {note}"))?;
            }
        }
        if vitest_scope.is_some() {
            let (scope, note) = vitest::impact(
                &options.root,
                &change,
                select::widens(&declared, &change).is_some(),
            );
            say(&mut human, &format!("crucible: {note}"))?;
            vitest_scope = scope;
        }
        if !js_files.is_empty() {
            let (scope, note) = js::impact(
                &options.root,
                &change,
                select::widens(&declared, &change).is_some(),
                &js_files,
            );
            say(&mut human, &format!("crucible: {note}"))?;
            js_files = scope;
        }
        if selection.files.is_empty() && vitest_scope.is_none() && js_files.is_empty() {
            let none = "No tests are affected by the given changes.";
            say(&mut human, none)?;
            if options.report.any() {
                steps.push(crucible_report::run::Step::skipped("tests", none, 0));
                let report = run_report::report(steps);
                run_report::write(
                    &options.report,
                    &report,
                    &options.root,
                    &declared.plugins,
                    &mut io::stdout(),
                )?;
            }
            return Ok(checks_failed);
        }
        if !files.is_empty() {
            say(
                &mut human,
                &format!(
                    "crucible: {} of {} test files reach the change",
                    selection.files.len(),
                    files.len()
                ),
            )?;
        }
        files = selection.files;
    }

    let asks = Asks {
        filter: options.filter.clone(),
        coverage: if options.coverage {
            Some(coverage::prepare(&cache)?)
        } else {
            None
        },
        observe: if options.observe {
            Some(observe::prepare(&cache)?)
        } else {
            None
        },
        // The PHP driver only when PHP files run: V8 covers the JavaScript side.
        driver: if options.coverage && !files.is_empty() {
            coverage::driver(&options.php)?
        } else {
            Vec::new()
        },
        browsers: declared
            .browser
            .as_ref()
            .map(|_| Arc::new(browser::Browsers::new(&options.root))),
    };

    // The event stream: the `--events` file, and each plugin fed it.
    let replaced = if options.report.machine() {
        Some("--format")
    } else if options.readers.teamcity {
        Some("--teamcity")
    } else if options.readers.testdox {
        Some("--testdox")
    } else {
        None
    };
    let mut targets = plugins::start(&options.plugins, &declared.plugins, &options.root, replaced)?;
    if let Some(path) = &options.events {
        targets.insert(
            0,
            Box::new(BufWriter::new(
                File::create(path).map_err(|e| format!("{}: {e}", path.display()))?,
            )),
        );
    }
    let mut stream = (!targets.is_empty()).then(|| Writer::new(plugins::Tee(targets)));
    let mut readers = readers::Readers::open(&options.readers, &options.root)?;
    readers.start();
    let (php_jobs, js_jobs) = split_jobs(options.jobs, files.len(), js_files.len());
    let jobs = php_jobs + js_jobs;
    emit(
        &mut stream,
        "run:start",
        vec![
            ("files", Value::from(files.len() + js_files.len())),
            ("jobs", Value::from(jobs)),
            ("declared", Value::from(declared.to_string())),
        ],
    )?;
    for check in &checked {
        let mut payload = vec![
            ("name", Value::from(check.name.clone())),
            ("outcome", Value::from(check.outcome)),
            ("duration", Value::from(check.duration)),
        ];
        if !check.reason.is_empty() {
            payload.push(("reason", Value::from(check.reason.clone())));
        }
        emit(&mut stream, "check:finish", payload)?;
    }

    // Largest first, which keeps the workers even, unless an order is asked for.
    let size = |file: &String| fs::metadata(options.root.join(file)).map_or(0, |m| m.len());
    let mut queued = files.clone();
    queued.sort_by_key(|file| std::cmp::Reverse(size(file)));
    if let Some(by) = &options.order.by {
        let seed = options.order.seed.unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_nanos() as u64)
        });
        queued = order::arrange(queued, by, seed, &history)?;
        let seed = if by == "random" {
            format!(", seed {seed}")
        } else {
            String::new()
        };
        say(
            &mut human,
            &format!("crucible: the files run in the order {by}{seed}"),
        )?;
    }

    // The map while the run goes (`crucible_ui`): on a terminal that redraws,
    // unless stdout is a report's, TeamCity's, testdox's or a plugin view's.
    let fullscreen = match (replaced, options.plugins.view.as_deref()) {
        (None, None | Some("auto" | "map")) => Some(false),
        (None, Some("map-fullscreen")) => Some(true),
        _ => None,
    };
    let mut live = fullscreen.and_then(|fullscreen| {
        let expected = if options.filter.is_some() {
            None
        } else {
            expected_tests(&history, queued.iter().chain(&js_files))
        };
        crucible_ui::live::Live::open(fullscreen, &brand(&files, &js_files), expected)
    });
    // Each finished test, for the tree the map leaves behind it.
    let mut finished_tests: Vec<(String, String, f64)> = Vec::new();

    let asks = Arc::new(asks);
    // The JavaScript runner is installed before any worker starts, so an
    // installation error cannot leave a PHP worker running with no consumer.
    let js_runner = (js_jobs > 0)
        .then(|| crucible_js::Runner::install(&std::env::temp_dir()))
        .transpose()
        .map_err(|e| format!("the JavaScript runner: {e}"))?;
    let php_rx = (php_jobs > 0).then(|| {
        start(
            &options, &runner, bootstrap, &declared, &asks, queued, php_jobs,
        )
    });
    let js_rx = js_runner.as_ref().and_then(|js_runner| {
        let declared_js = declared.js.as_ref()?;
        let start = js::Start {
            runner: js_runner,
            declared: declared_js,
            root: &options.root,
            filter: options.filter.as_deref(),
            compile_cache: cache.join("node-compile"),
            coverage: asks.coverage.clone(),
        };
        Some(js::start(&start, js_files.clone(), js_jobs))
    });
    // PHP and JavaScript workers run together; one channel carries both streams
    // to the single consumer, which owns the tally, history, stream and map.
    let (tx, rx) = mpsc::channel();
    let forwarders: Vec<_> = php_rx
        .into_iter()
        .chain(js_rx)
        .map(|source| {
            let tx = tx.clone();
            thread::spawn(move || {
                for message in source {
                    if tx.send(message).is_err() {
                        break;
                    }
                }
            })
        })
        .collect();
    drop(tx);
    let mut tally = Tally::default();
    // What the workers say, PHP's and JavaScript's, into the stream and the tally.
    let mut consume = |rx: &mpsc::Receiver<Message>| -> Result<(), String> {
        loop {
            let message = match rx.recv_timeout(Duration::from_millis(250)) {
                Ok(message) => message,
                // Nothing said: the map's clock still moves.
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if let Some(live) = live.as_mut() {
                        live.tick();
                    }
                    continue;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            };
            match message {
                Message::Event(frame) => {
                    emit(&mut stream, &frame.event, frame.payload.clone())?;
                    let text = |field: &str| frame.payload.get(field).and_then(Value::as_str);
                    if frame.event == "test:start"
                        && let Some(live) = live.as_mut()
                    {
                        live.started(text("id").unwrap_or_default());
                    }
                    if frame.event == "test:finish" {
                        let (id, outcome) = (
                            text("id").unwrap_or_default(),
                            text("outcome").unwrap_or_default(),
                        );
                        readers.test(id, outcome);
                        let duration = frame.payload.get("duration").and_then(Value::as_f64);
                        history.record(id, outcome, duration, false);
                        if let Some(live) = live.as_mut() {
                            live.finished(outcome);
                        }
                        finished_tests.push((
                            id.to_owned(),
                            outcome.to_owned(),
                            duration.unwrap_or(0.0),
                        ));
                    }
                    tally.event(frame);
                }
                Message::Stray { file, line } => tally.strays.push((file, line)),
                Message::Ended { file, code, stderr } => tally.ended(file, code, stderr),
            }
        }
        Ok(())
    };
    consume(&rx)?;
    for forwarder in forwarders {
        let _ = forwarder.join();
    }
    if let Some(browsers) = &asks.browsers {
        browsers.close();
    }
    // The map comes down before anything else is written.
    let map_shown = live.take().map(crucible_ui::live::Live::close).is_some();

    // The JavaScript tier, after the PHP files, folded into the same tally and stream.
    let mut vitest_files = 0;
    if let Some(scope) = &vitest_scope {
        let binary = declared.vitest.as_ref().and_then(Option::as_deref);
        let ran = vitest::run(&options.root, binary, scope, options.filter.as_deref());
        vitest_files = ran.files;
        tally.left_out += ran.left_out;
        emit(
            &mut stream,
            "suite:start",
            [("file", Value::from("vitest"))],
        )?;
        let mut counts: BTreeMap<&str, u64> = BTreeMap::new();
        for test in ran.tests {
            emit(
                &mut stream,
                "test:start",
                [("id", Value::from(test.id.clone()))],
            )?;
            let mut payload = vec![
                ("id", Value::from(test.id.clone())),
                ("outcome", Value::from(test.outcome)),
                ("duration", Value::from(test.duration)),
            ];
            if !test.message.is_empty() {
                payload.push(("message", Value::from(test.message.clone())));
            }
            emit(&mut stream, "test:finish", payload)?;
            readers.test(&test.id, test.outcome);
            history.record(&test.id, test.outcome, Some(test.duration), false);
            *counts.entry(test.outcome).or_default() += 1;
            tally.finished(test.id, test.outcome.to_owned(), test.message);
        }
        let counts: Map<String, Value> = counts
            .into_iter()
            .map(|(k, v)| (k.to_owned(), Value::from(v)))
            .collect();
        emit(
            &mut stream,
            "suite:finish",
            [
                ("file", Value::from("vitest")),
                ("counts", Value::Object(counts)),
                ("left_out", Value::from(ran.left_out)),
            ],
        )?;
    }

    let duration = started.elapsed().as_secs_f64();
    let counts: Map<String, Value> = tally
        .counts
        .iter()
        .map(|(k, v)| (k.clone(), Value::from(*v)))
        .collect();
    emit(
        &mut stream,
        "run:finish",
        vec![
            ("duration", Value::from(duration)),
            ("counts", Value::Object(counts)),
            ("complete", Value::from(tally.broken.is_empty())),
        ],
    )?;
    // The stream ends: each plugin's input closes and it is waited for, so a
    // progress view is done before the run says what it came to.
    drop(stream);

    readers.finish(duration);
    // What the tests came to, said and kept as the `tests` step's detail.
    let mut said = Vec::new();
    tally
        .report(
            &mut said,
            files.len() + vitest_files + js_files.len(),
            duration,
        )
        .map_err(|e| e.to_string())?;
    let mut code = tally.exit_code().max(checks_failed);
    let mut tests_failed = tally.exit_code() == 1;
    if checks_failed == 1 {
        let failed = checked
            .iter()
            .filter(|check| check.outcome != "pass")
            .count();
        writeln!(said, "{failed} of {} checks did not pass", checked.len())
            .map_err(|e| e.to_string())?;
    }
    if let Some(filter) = &options.filter
        && tally.counts.is_empty()
    {
        writeln!(said, "No test matches the filter {filter:?}.").map_err(|e| e.to_string())?;
        code = 1;
        tests_failed = true;
    }
    if map_shown {
        // What the map leaves: the passed tree, then the problems and counts,
        // then the verdict, last so it is what is on screen.
        let color = crucible_ui::capabilities::Capabilities::detect().color;
        let finished: Vec<_> = finished_tests
            .iter()
            .map(|(id, outcome, duration)| crucible_ui::report::Finished {
                id,
                outcome,
                duration: *duration,
            })
            .collect();
        let mut tree = crucible_ui::report::passed_tree(&finished, color).join("\n");
        if !tree.is_empty() {
            tree.push_str("\n\n");
        }
        human
            .write_all(tree.as_bytes())
            .map_err(|e| e.to_string())?;
        human.write_all(&said).map_err(|e| e.to_string())?;
        let (verdict, style) = crucible_ui::report::verdict(
            &tally.counts,
            tally.broken.len(),
            usize::from(checks_failed),
        );
        let mut line = crucible_ui::screen::Screen::new(verdict.chars().count(), 1);
        line.put(0, 0, verdict, style);
        writeln!(human, "{}", line.render_row(0, color)).map_err(|e| e.to_string())?;
    } else {
        human.write_all(&said).map_err(|e| e.to_string())?;
    }
    steps.push(run_report::step(
        "tests",
        !tests_failed,
        &String::from_utf8_lossy(&said),
        duration,
    ));

    if options.coverage {
        let dir = cache.join("coverage.tmp");
        let mut said = Vec::new();
        js::coverage_artifacts(&dir, &options.root, &js_files, &declared.source)?;
        let covered: Vec<String> = files.iter().chain(&js_files).cloned().collect();
        let met = match coverage::Merged::read(&dir, &covered) {
            Ok(merged) => {
                merged.write(&cache, &options.root)?;
                cache::index(&cache)?;
                merged
                    .report(&mut said, &options.root, &declared)
                    .map_err(|e| e.to_string())?
            }
            Err(why) => {
                writeln!(said, "Coverage: {why}").map_err(|e| e.to_string())?;
                false
            }
        };
        if !met {
            code = 1;
        }
        human.write_all(&said).map_err(|e| e.to_string())?;
        steps.push(run_report::step(
            "coverage",
            met,
            &String::from_utf8_lossy(&said),
            0.0,
        ));
        let _ = fs::remove_dir_all(&dir);
    }

    if options.observe {
        let dir = cache.join("observe.tmp");
        let merged = observe::Merged::read(&dir, &files)?;
        merged.write(&cache)?;
        cache::index(&cache)?;
        let mut said = Vec::new();
        let held = merged.report(&mut said).map_err(|e| e.to_string())?;
        if !held {
            code = 1;
        }
        human.write_all(&said).map_err(|e| e.to_string())?;
        steps.push(run_report::step(
            "types",
            held,
            &String::from_utf8_lossy(&said),
            0.0,
        ));
        let _ = fs::remove_dir_all(&dir);
    }
    if let Err(why) = order::save(&cache, &history) {
        say(
            &mut human,
            &format!("crucible: the history was not saved: {why}"),
        )?;
    }
    human.flush().map_err(|e| e.to_string())?;
    if options.report.any() {
        let report = run_report::report(steps);
        run_report::write(
            &options.report,
            &report,
            &options.root,
            &declared.plugins,
            &mut io::stdout(),
        )?;
    }
    Ok(code)
}

/// The tests the files to run held in the history, when every one of them
/// is there; none when a file is new to it, so the map's total grows.
fn expected_tests<'a>(
    history: &crucible_rules::history::History,
    files: impl Iterator<Item = &'a String>,
) -> Option<usize> {
    let mut per_file: BTreeMap<&str, usize> = BTreeMap::new();
    for id in history.tests.keys() {
        if let Some((file, _)) = id.split_once("::") {
            *per_file.entry(file).or_default() += 1;
        }
    }
    let mut total = 0;
    for file in files {
        total += per_file.get(file.as_str()).copied()?;
    }
    (total > 0).then_some(total)
}

/// Splits the run's worker budget between PHP and JavaScript files in
/// proportion to their counts. A side with work gets at least one worker, so
/// both sides run together; `--jobs 1` with both sides therefore starts two
/// workers, one per side, and never more than one per selected file.
fn split_jobs(jobs: usize, php: usize, js: usize) -> (usize, usize) {
    let total = php + js;
    if total == 0 {
        return (0, 0);
    }
    if js == 0 {
        return (jobs.min(php).max(1), 0);
    }
    if php == 0 {
        return (0, jobs.min(js).max(1));
    }
    let workers = jobs.min(total).max(2);
    let php_jobs = ((workers * php + total / 2) / total).clamp(1, workers - 1);
    (php_jobs, workers - php_jobs)
}

/// The map's title: crucible's release and the sides the run runs.
fn brand(php: &[String], js: &[String]) -> String {
    let release: Vec<&str> = env!("CARGO_PKG_VERSION").split('.').take(2).collect();
    let sides = match (php.is_empty(), js.is_empty()) {
        (false, false) => "PHP + JavaScript",
        (true, false) => "JavaScript",
        _ => "PHP",
    };
    format!("crucible v{} · {sides}", release.join("."))
}

/// Starts `jobs` workers on `files`, in their order, and returns what they
/// say. The channel closes when the last worker ends.
fn start(
    options: &Options,
    runner: &Runner,
    bootstrap: Option<PathBuf>,
    declared: &Arc<Declared>,
    asks: &Arc<Asks>,
    files: Vec<String>,
    jobs: usize,
) -> mpsc::Receiver<Message> {
    let queue = Arc::new(Mutex::new(VecDeque::from(files)));
    let gate = Arc::new(Gate::default());
    let (tx, rx) = mpsc::channel();

    for _ in 0..jobs {
        let queue = Arc::clone(&queue);
        let gate = Arc::clone(&gate);
        let tx = tx.clone();
        let runner = runner.clone();
        let php = options.php.clone();
        let root = options.root.clone();
        let bootstrap = bootstrap.clone();
        let declared = Arc::clone(declared);
        let asks = Arc::clone(asks);
        thread::spawn(move || {
            let names: Vec<&str> = declared.declare.iter().map(String::as_str).collect();
            let source: Vec<&str> = declared.source.iter().map(String::as_str).collect();
            let ini: Vec<(&str, &str)> = declared
                .ini
                .iter()
                .map(|(name, value)| (name.as_str(), value.as_str()))
                .collect();
            let driver: Vec<(&str, &str)> = asks
                .driver
                .iter()
                .map(|(name, value)| (name.as_str(), value.as_str()))
                .collect();
            let worker = Worker {
                runner: &runner,
                php: &php,
                root: &root,
                bootstrap: bootstrap.as_deref(),
                declarations: Declarations {
                    names: &names,
                    source: &source,
                    ini: &ini,
                    browser: declared.browser.as_deref(),
                },
                filter: asks.filter.as_deref(),
                coverage: asks.coverage.as_deref(),
                observe: asks.observe.as_deref(),
                driver: &driver,
                gate: &gate,
                browsers: asks.browsers.as_ref(),
            };
            loop {
                let Some(file) = queue
                    .lock()
                    .expect("no worker panics holding the queue")
                    .pop_front()
                else {
                    break;
                };
                gate.enter();
                let alone = run_file(&worker, file, &tx);
                gate.leave(alone);
            }
        });
    }
    rx
}

/// Which files run at once. Every file enters before its `php` starts and
/// leaves when it ends. A file that calls `alone()` stops at the gate after it
/// loads: it waits until no other file runs, and while it waits or runs no
/// file enters, so one waiting is never starved by files that keep starting.
#[derive(Default)]
struct Gate {
    state: Mutex<GateState>,
    changed: Condvar,
}

#[derive(Default)]
struct GateState {
    /// Files started and not waiting to run alone, the one running alone too.
    running: usize,
    /// Files waiting to run alone.
    waiting: usize,
    /// Whether a file is running alone.
    alone: bool,
}

impl Gate {
    fn lock(&self) -> std::sync::MutexGuard<'_, GateState> {
        self.state
            .lock()
            .expect("no worker panics holding the gate")
    }

    fn enter(&self) {
        let state = self.lock();
        let mut state = self
            .changed
            .wait_while(state, |s| s.alone || s.waiting > 0)
            .expect("no worker panics holding the gate");
        state.running += 1;
    }

    /// Returns once the calling file, already entered, runs alone.
    fn wait_alone(&self) {
        let mut state = self.lock();
        state.running -= 1;
        state.waiting += 1;
        self.changed.notify_all();
        let mut state = self
            .changed
            .wait_while(state, |s| s.alone || s.running > 0)
            .expect("no worker panics holding the gate");
        state.waiting -= 1;
        state.alone = true;
        state.running += 1;
    }

    fn leave(&self, alone: bool) {
        let mut state = self.lock();
        state.running -= 1;
        if alone {
            state.alone = false;
        }
        self.changed.notify_all();
    }
}

/// What every file a worker runs shares.
struct Worker<'a> {
    runner: &'a Runner,
    php: &'a str,
    root: &'a Path,
    bootstrap: Option<&'a Path>,
    declarations: Declarations<'a>,
    filter: Option<&'a str>,
    coverage: Option<&'a Path>,
    observe: Option<&'a Path>,
    driver: &'a [(&'a str, &'a str)],
    gate: &'a Gate,
    /// The run's browser, when it declares one.
    browsers: Option<&'a Arc<browser::Browsers>>,
}

/// Runs one file and sends its events as they come, then how it ended.
/// Returns whether the file ran alone.
fn run_file(worker: &Worker, file: String, tx: &mpsc::Sender<Message>) -> bool {
    let Worker {
        runner,
        php,
        root,
        bootstrap,
        declarations,
        filter,
        coverage,
        observe,
        driver,
        gate,
        browsers,
    } = worker;
    let artifact = coverage.map(|dir| coverage::artifact(dir, &file));
    let observed = observe.map(|dir| coverage::artifact(dir, &file));
    let asked = Asked {
        filter: *filter,
        coverage: artifact.as_deref(),
        observe: observed.as_deref(),
        ini: driver,
    };
    let spawned = runner
        .command(php, root, *bootstrap, declarations, &asked, &file)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(e) => {
            let _ = tx.send(Message::Ended {
                file,
                code: None,
                stderr: format!("{php} did not start: {e}"),
            });
            return false;
        }
    };
    // The runner reads stdin only for the answers to what it asks (`answer`)
    // and, while it waits, its pages' requests (`browser`).
    let stdin = Arc::new(Mutex::new(child.stdin.take()));
    let session =
        browsers.map(|browsers| browser::Session::new(Arc::clone(browsers), Arc::clone(&stdin)));
    let mut alone = false;
    let mut watch = None;

    // stderr is drained on its own thread, so a runner filling that pipe
    // never stalls on it while its stdout is read here.
    let mut stderr_pipe = child.stderr.take().expect("stderr is piped");
    let stderr = thread::spawn(move || {
        let mut text = Vec::new();
        let _ = stderr_pipe.read_to_end(&mut text);
        String::from_utf8_lossy(&text).into_owned()
    });

    let stdout = BufReader::new(child.stdout.take().expect("stdout is piped"));
    for line in stdout.split(b'\n') {
        let Ok(line) = line else { break };
        let line = String::from_utf8_lossy(&line).into_owned();
        let message = match Frame::parse(&line) {
            // The browser's traffic is the runner's and crucible's alone.
            Ok(frame) if frame.event.starts_with("browser:") => {
                match (&session, frame.event.as_str()) {
                    (Some(session), "browser:ask") => session.ask(frame.payload),
                    (Some(session), _) => session.respond(frame.payload),
                    (None, _) => say(&stdin, r#"{"error":"the run declares no browser"}"#),
                }
                continue;
            }
            Ok(frame) => {
                if let Some(said) = answer(&frame, gate, &mut alone, &mut watch) {
                    say(&stdin, &said);
                }
                Message::Event(frame)
            }
            Err(_) => Message::Stray {
                file: file.clone(),
                line,
            },
        };
        let _ = tx.send(message);
    }
    if let Some(session) = &session {
        session.close();
    }
    stdin
        .lock()
        .expect("no thread panics writing to the runner")
        .take();

    let code = child.wait().ok().and_then(|status| status.code());
    let stderr = stderr.join().unwrap_or_default();
    let _ = tx.send(Message::Ended { file, code, stderr });
    alone
}

/// One line to the runner, when it still reads.
fn say(stdin: &Mutex<Option<std::process::ChildStdin>>, line: &str) {
    if let Some(to) = stdin
        .lock()
        .expect("no thread panics writing to the runner")
        .as_mut()
    {
        let _ = to
            .write_all(format!("{line}\n").as_bytes())
            .and_then(|()| to.flush());
    }
}

/// What crucible answers a runner that asks: `suite:alone` once no other file
/// runs; `test:watch` once the path is watched, or why not; `test:wait` once
/// the watched path changes or the seconds pass. Any other event asks nothing.
fn answer(
    frame: &Frame,
    gate: &Gate,
    alone: &mut bool,
    watch: &mut Option<Watch>,
) -> Option<String> {
    match frame.event.as_str() {
        "suite:alone" => {
            if !*alone {
                gate.wait_alone();
                *alone = true;
            }
            Some("go".to_owned())
        }
        "test:watch" => {
            let path = frame
                .payload
                .get("path")
                .and_then(Value::as_str)
                .unwrap_or_default();
            match Watch::new(Path::new(path)) {
                Ok(watching) => {
                    *watch = Some(watching);
                    Some("watching".to_owned())
                }
                Err(why) => {
                    *watch = None;
                    Some(format!("not watched: {why}"))
                }
            }
        }
        "test:wait" => {
            let seconds = frame
                .payload
                .get("seconds")
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
                .max(0.0);
            let woke = watch
                .as_mut()
                .map(|watching| watching.wait(Duration::from_secs_f64(seconds)));
            Some(match woke {
                Some(Ok(true)) => "changed".to_owned(),
                Some(Ok(false)) => "timeout".to_owned(),
                Some(Err(why)) => format!("not watched: {why}"),
                None => "not watched".to_owned(),
            })
        }
        _ => None,
    }
}

fn emit<W: Write, K: AsRef<str>>(
    stream: &mut Option<Writer<W>>,
    name: &str,
    payload: impl IntoIterator<Item = (K, Value)>,
) -> Result<(), String> {
    match stream {
        Some(writer) => writer
            .emit(name, payload)
            .map(drop)
            .map_err(|e| format!("the event stream: {e}")),
        None => Ok(()),
    }
}

/// What the run came to.
#[derive(Default)]
struct Tally {
    counts: BTreeMap<String, u64>,
    /// Tests the filter left out.
    left_out: u64,
    /// Tests that neither passed nor skipped: id, outcome, message.
    noted: Vec<(String, String, String)>,
    /// Files whose runner did not end with 0: file, code, stderr.
    broken: Vec<(String, Option<i32>, String)>,
    /// What runners that ended well wrote to stderr: file, text.
    said: Vec<(String, String)>,
    strays: Vec<(String, String)>,
}

impl Tally {
    fn event(&mut self, frame: Frame) {
        if frame.event == "suite:finish" {
            self.left_out += frame
                .payload
                .get("left_out")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            return;
        }
        if frame.event != "test:finish" {
            return;
        }
        let text = |field: &str| {
            frame
                .payload
                .get(field)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        self.finished(text("id"), text("outcome"), text("message"));
    }

    fn finished(&mut self, id: String, outcome: String, message: String) {
        *self.counts.entry(outcome.clone()).or_default() += 1;
        if outcome != "pass" && outcome != "skip" {
            self.noted.push((id, outcome, message));
        }
    }

    fn ended(&mut self, file: String, code: Option<i32>, stderr: String) {
        if code == Some(0) {
            if !stderr.trim().is_empty() {
                self.said.push((file, stderr));
            }
        } else {
            self.broken.push((file, code, stderr));
        }
    }

    /// 1 when a test ended as an outcome the rules call a defect, or a file
    /// did not load; else 0.
    fn exit_code(&self) -> u8 {
        let defect = self
            .counts
            .keys()
            .any(|name| rules().outcome(name).is_none_or(|outcome| outcome.defect));
        u8::from(defect || !self.broken.is_empty())
    }

    fn report(&mut self, out: &mut impl Write, files: usize, duration: f64) -> io::Result<()> {
        self.noted.sort();
        for (id, outcome, message) in &self.noted {
            writeln!(out, "{:<5} {id}", outcome.to_uppercase())?;
            for line in message.lines() {
                writeln!(out, "      {line}")?;
            }
        }
        self.broken.sort();
        for (file, code, stderr) in &self.broken {
            let code =
                code.map_or_else(|| "no exit code".to_owned(), |code| format!("exit {code}"));
            writeln!(out, "BROKE {file} ({code})")?;
            for line in stderr.lines() {
                writeln!(out, "      {line}")?;
            }
        }
        self.said.sort();
        for (file, stderr) in &self.said {
            let who = if crucible_js::is_test_file(file) {
                "node"
            } else {
                "PHP"
            };
            writeln!(out, "{who} said, running {file}:")?;
            for line in stderr.lines() {
                writeln!(out, "      {line}")?;
            }
        }
        for (file, line) in &self.strays {
            writeln!(out, "STRAY {file}: {line}")?;
        }

        // The counts in the rules' order of outcomes, then any word they lack.
        let known = rules().outcomes.iter().map(|outcome| outcome.name.as_str());
        let mut parts: Vec<String> = known
            .filter_map(|name| self.counts.get(name).map(|n| format!("{n} {name}")))
            .collect();
        parts.extend(
            self.counts
                .iter()
                .filter(|(name, _)| rules().outcome(name).is_none())
                .map(|(name, n)| format!("{n} {name}")),
        );
        let tests: u64 = self.counts.values().sum();
        writeln!(
            out,
            "{tests} tests in {files} files, {duration:.2} s: {}",
            parts.join(", ")
        )?;
        if self.left_out > 0 {
            writeln!(out, "{} tests left out by the filter", self.left_out)?;
        }
        if !self.broken.is_empty() {
            writeln!(out, "{} files did not load", self.broken.len())?;
        }
        Ok(())
    }
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut options = Options {
        root: std::env::current_dir().map_err(|e| e.to_string())?,
        php: "php".to_owned(),
        jobs: thread::available_parallelism().map_or(1, usize::from),
        events: None,
        filter: None,
        changed: None,
        related: Vec::new(),
        coverage: false,
        observe: false,
        readers: readers::Asked::default(),
        report: run_report::Asked::default(),
        order: order::Asked::default(),
        plugins: plugins::Asked::default(),
        paths: Vec::new(),
        config: None,
        no_config: false,
    };
    while let Some(arg) = args.next() {
        let mut value = |name: &str| {
            args.next()
                .ok_or_else(|| format!("{name} needs a value\n{USAGE}"))
        };
        match arg.as_str() {
            "--filter" => {
                let pattern = value("--filter")?;
                if pattern.is_empty() {
                    return Err(format!(
                        "--filter takes a pattern, and this one is empty\n{USAGE}"
                    ));
                }
                options.filter = Some(pattern);
            }
            // Bare or with `=`, never taking the next argument: a path there stays a path.
            "--changed" => options.changed = Some("HEAD".to_owned()),
            flag if flag.starts_with("--changed=") => {
                let reference = &flag["--changed=".len()..];
                if reference.is_empty() {
                    return Err(format!("--changed= names no reference\n{USAGE}"));
                }
                options.changed = Some(reference.to_owned());
            }
            "--related" => options.related.push(PathBuf::from(value("--related")?)),
            "--coverage" => options.coverage = true,
            "--observe-types" => options.observe = true,
            "--root" => options.root = PathBuf::from(value("--root")?),
            "--php" => options.php = value("--php")?,
            "--jobs" => {
                options.jobs = value("--jobs")?
                    .parse()
                    .ok()
                    .filter(|jobs| *jobs > 0)
                    .ok_or_else(|| format!("--jobs takes a whole number above 0\n{USAGE}"))?;
            }
            "--events" => options.events = Some(PathBuf::from(value("--events")?)),
            "--config" => options.config = Some(PathBuf::from(value("--config")?)),
            "--no-config" => options.no_config = true,
            "--help" | "-h" => return Err(USAGE.to_owned()),
            flag if flag.starts_with("--") => {
                let taken = match options.readers.take(flag, || value(flag)) {
                    Some(taken) => Some(taken),
                    None => match options.report.take(flag, || value(flag)) {
                        Some(taken) => Some(taken),
                        None => match options.order.take(flag, || value(flag)) {
                            Some(taken) => Some(taken),
                            None => options.plugins.take(flag, || value(flag)),
                        },
                    },
                };
                match taken {
                    Some(taken) => taken?,
                    None => return Err(format!("no option {flag}\n{USAGE}")),
                }
            }
            path => options.paths.push(PathBuf::from(path)),
        }
    }
    if options.no_config && options.config.is_some() {
        return Err(format!(
            "--no-config and --config cannot be combined\n{USAGE}"
        ));
    }
    options.root =
        paths::canonical(&options.root).map_err(|e| format!("{}: {e}", options.root.display()))?;
    options
        .order
        .check()
        .map_err(|why| format!("{why}\n{USAGE}"))?;
    Ok(options)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The long options a text names, each `--name` up to a space, `[`, `=` or `]`.
    fn longs(text: &str) -> std::collections::BTreeSet<String> {
        text.split("--")
            .skip(1)
            .filter_map(|rest| {
                let name: String = rest
                    .chars()
                    .take_while(|c| c.is_ascii_lowercase() || *c == '-')
                    .collect();
                (!name.is_empty()).then_some(name)
            })
            .collect()
    }

    #[test]
    fn worker_budget_is_split_between_php_and_js_sides() {
        assert_eq!((0, 0), split_jobs(4, 0, 0));
        assert_eq!((4, 0), split_jobs(4, 10, 0));
        assert_eq!((2, 0), split_jobs(8, 2, 0));
        assert_eq!((0, 3), split_jobs(8, 0, 3));
        assert_eq!((2, 2), split_jobs(4, 10, 10));
        assert_eq!((3, 1), split_jobs(4, 9, 1));
        assert_eq!((1, 1), split_jobs(1, 1, 1));
    }

    #[test]
    fn config_and_no_config_are_opposites() {
        let options = parse(["--no-config".to_owned()].into_iter()).expect("no config");
        assert!(options.no_config);

        let options =
            parse(["--config".to_owned(), "ci.md".to_owned()].into_iter()).expect("config");
        assert_eq!(Some(PathBuf::from("ci.md")), options.config);

        assert!(
            parse(
                [
                    "--no-config".to_owned(),
                    "--config".to_owned(),
                    "ci.md".to_owned()
                ]
                .into_iter()
            )
            .is_err()
        );
    }

    #[test]
    fn help_documents_every_php_option_and_only_options_that_parse() {
        // HELP.md's PHP options table against the parser and the usage line,
        // as D-058 holds the Rust side's table to its parser (D-079).
        let help = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../HELP.md"))
            .expect("HELP.md");
        let table = help
            .split("\n## PHP options\n")
            .nth(1)
            .and_then(|rest| rest.split("\n## ").next())
            .expect("a PHP options table");
        let documented: std::collections::BTreeSet<String> = table
            .lines()
            .filter_map(|line| line.strip_prefix("| `--"))
            .filter_map(|row| row.split([' ', '[', '=', '`']).next())
            .map(str::to_owned)
            .collect();

        let mut usage = longs(USAGE);
        usage.insert("help".to_owned());
        assert_eq!(
            usage, documented,
            "HELP.md's PHP options and the usage line differ"
        );

        for long in &documented {
            let flag = format!("--{long}");
            let value = match long.as_str() {
                "root" => ".",
                "jobs" | "random-order-seed" => "1",
                "format" => "json",
                "report" => "junit=junit.xml",
                "order-by" => "random",
                _ => "x",
            };
            let mut line = vec![flag.clone(), value.to_owned()];
            if long == "random-order-seed" {
                line.extend(["--order-by".to_owned(), "random".to_owned()]);
            }
            if let Err(why) = parse(line.into_iter()) {
                assert!(
                    !why.starts_with("no option"),
                    "HELP.md documents {flag}, which does not parse: {why}"
                );
            }
        }
    }
}
