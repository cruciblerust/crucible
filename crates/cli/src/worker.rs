//! Run workers, event payloads and the run tally.

use super::*;

/// The tests the files to run held in the history, when every one of them
/// is there; none when a file is new to it, so the map's total grows.
pub(super) fn expected_tests<'a>(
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

pub(super) fn copy_dir(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// Splits the run's worker budget between PHP and JavaScript files in
/// proportion to their counts. A side with work gets at least one worker, so
/// both sides run together; `--jobs 1` with both sides therefore starts two
/// workers, one per side, and never more than one per selected file.
pub(super) fn split_jobs(jobs: usize, php: usize, js: usize) -> (usize, usize) {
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
pub(super) fn brand(php: &[String], js: &[String]) -> String {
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
#[allow(clippy::too_many_arguments)]
pub(super) fn start(
    options: &Options,
    runner: &Runner,
    bootstrap: Option<PathBuf>,
    declared: &Arc<Declared>,
    asks: &Arc<Asks>,
    files: Vec<String>,
    jobs: usize,
    cache_dir: PathBuf,
    result_cache: Arc<result_cache::ResultCache>,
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
        let exclude_filter = options.exclude_filter.clone();
        let line = options.line;
        let lock_timeout = options.lock_timeout;
        let cache_dir = cache_dir.clone();
        let result_cache = Arc::clone(&result_cache);
        let update_snapshots = options.update_snapshots;
        let bootstrap = bootstrap.clone();
        let declared = Arc::clone(declared);
        let asks = Arc::clone(asks);
        thread::spawn(move || {
            let (names, source, ini) = declared_lists(&declared);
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
                exclude_filter: &exclude_filter,
                update_snapshots,
                coverage: asks.coverage.as_deref(),
                observe: asks.observe.as_deref(),
                driver: &driver,
                gate: &gate,
                browsers: asks.browsers.as_ref(),
                memo: asks.memo.as_path(),
                selection: asks.selection.as_deref(),
                repeat: asks.repeat,
                retries: asks.retries,
                stop_on_failure: asks.stop_on_failure,
                shard: asks.shard,
                line,
                cache_dir: &cache_dir,
                result_cache: &result_cache,
                lock_timeout,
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
pub(super) struct Gate {
    state: Mutex<GateState>,
    changed: Condvar,
}

#[derive(Default)]
pub(super) struct GateState {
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
pub(super) struct Worker<'a> {
    runner: &'a Runner,
    php: &'a str,
    root: &'a Path,
    bootstrap: Option<&'a Path>,
    declarations: Declarations<'a>,
    filter: Option<&'a str>,
    exclude_filter: &'a [String],
    update_snapshots: bool,
    coverage: Option<&'a Path>,
    observe: Option<&'a Path>,
    driver: &'a [(&'a str, &'a str)],
    gate: &'a Gate,
    /// The run's browser, when it declares one.
    browsers: Option<&'a Arc<browser::Browsers>>,
    /// The run's shared memo folder.
    memo: &'a Path,
    /// Selection criteria JSON.
    selection: Option<&'a str>,
    repeat: usize,
    retries: usize,
    stop_on_failure: bool,
    shard: Option<(usize, usize)>,
    /// Run only the test at or above this Markdown line.
    line: Option<u64>,
    cache_dir: &'a Path,
    result_cache: &'a result_cache::ResultCache,
    lock_timeout: Duration,
}

/// Runs one file and sends its events as they come, then how it ended.
/// Returns whether the file ran alone.
pub(super) fn run_file(worker: &Worker, file: String, tx: &mpsc::Sender<Message>) -> bool {
    let Worker {
        runner,
        php,
        root,
        bootstrap,
        declarations,
        filter,
        exclude_filter,
        update_snapshots,
        coverage,
        observe,
        driver,
        gate,
        browsers,
        memo,
        selection,
        repeat,
        retries,
        stop_on_failure,
        shard,
        line,
        cache_dir,
        result_cache,
        lock_timeout,
    } = worker;
    let mut _lock = None;
    match lock::acquire(cache_dir, &format!("file:{file}"), Some(*lock_timeout)) {
        Ok(Some(held)) => _lock = Some(held),
        Ok(None) => {
            let _ = tx.send(Message::Ended {
                file: file.clone(),
                code: Some(2),
                stderr: format!(
                    "locked: another Crucible run held {} for {} s",
                    file,
                    lock_timeout.as_secs_f64()
                ),
            });
            return false;
        }
        Err(error) => {
            let _ = tx.send(Message::Ended {
                file: file.clone(),
                code: Some(2),
                stderr: format!("lock: {error}"),
            });
            return false;
        }
    }
    let fingerprint = result_cache.fingerprint(&file);
    if let Some(fp) = fingerprint.as_deref()
        && let Some(tests) = result_cache.load_valid(&file, fp)
    {
        emit_cached(tx, &file, tests, *lock_timeout);
        return false;
    }
    let artifact = coverage.map(|dir| coverage::artifact(dir, &file));
    let observed = observe.map(|dir| coverage::artifact(dir, &file));
    let excluded: Vec<&str> = exclude_filter.iter().map(String::as_str).collect();
    let asked = Asked {
        filter: *filter,
        exclude: &excluded,
        coverage: artifact.as_deref(),
        observe: observed.as_deref(),
        memo: Some(memo),
        selection: *selection,
        repeat: *repeat,
        retries: *retries,
        stop_on_failure: *stop_on_failure,
        shard: *shard,
        list_only: false,
        line: *line,
        ini: driver,
    };
    let mut command = runner.command(php, root, *bootstrap, declarations, &asked, &file);
    if *update_snapshots {
        command.env("CRUCIBLE_UPDATE_SNAPSHOTS", "1");
    }
    let spawned = command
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
    let mut finished_for_cache: Vec<result_cache::CachedTest> = Vec::new();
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
                if frame.event == "test:finish"
                    && let (Some(id), Some(outcome)) = (
                        frame.payload.get("id").and_then(Value::as_str),
                        frame.payload.get("outcome").and_then(Value::as_str),
                    )
                {
                    finished_for_cache.push(result_cache::CachedTest {
                        id: id.to_owned(),
                        outcome: outcome.to_owned(),
                        duration: frame
                            .payload
                            .get("duration")
                            .and_then(Value::as_f64)
                            .unwrap_or(0.0),
                    });
                }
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
    if let Some(fp) = fingerprint.as_deref()
        && code == Some(0)
        && stderr.trim().is_empty()
        && !finished_for_cache.is_empty()
        && finished_for_cache.iter().any(|test| test.outcome == "pass")
        && finished_for_cache
            .iter()
            .all(|test| matches!(test.outcome.as_str(), "pass" | "skip"))
        && result_cache.unchanged(&file, fp)
    {
        let _ = result_cache.save(&file, fp, finished_for_cache);
    }
    let _ = tx.send(Message::Ended { file, code, stderr });
    alone
}

/// Emit the events of a file whose cached result was reused.
pub(super) fn emit_cached(
    tx: &mpsc::Sender<Message>,
    file: &str,
    tests: Vec<result_cache::CachedTest>,
    _lock_timeout: Duration,
) {
    let frame = |event: &str, payload: Map<String, Value>| {
        Message::Event(Frame {
            ver: 1,
            event: event.to_owned(),
            ts: String::new(),
            seq: 0,
            payload,
        })
    };
    let mut start = Map::new();
    start.insert("file".to_owned(), Value::from(file));
    let _ = tx.send(frame("suite:start", start));
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    for test in tests {
        let outcome = if test.outcome == "pass" {
            "cached"
        } else {
            "skip"
        };
        let mut test_start = Map::new();
        test_start.insert("id".to_owned(), Value::from(test.id.clone()));
        let _ = tx.send(frame("test:start", test_start));
        let mut finish = Map::new();
        finish.insert("id".to_owned(), Value::from(test.id));
        finish.insert("outcome".to_owned(), Value::from(outcome));
        finish.insert("duration".to_owned(), Value::from(test.duration));
        finish.insert("cached".to_owned(), Value::from(true));
        let _ = tx.send(frame("test:finish", finish));
        *counts.entry(outcome.to_owned()).or_default() += 1;
    }
    let mut suite = Map::new();
    suite.insert("file".to_owned(), Value::from(file));
    suite.insert(
        "counts".to_owned(),
        Value::Object(
            counts
                .into_iter()
                .map(|(k, v)| (k, Value::from(v)))
                .collect(),
        ),
    );
    suite.insert("left_out".to_owned(), Value::from(0));
    let _ = tx.send(frame("suite:finish", suite));
    let _ = tx.send(Message::Ended {
        file: file.to_owned(),
        code: Some(0),
        stderr: String::new(),
    });
}

/// One line to the runner, when it still reads.
pub(super) fn say(stdin: &Mutex<Option<std::process::ChildStdin>>, line: &str) {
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
pub(super) fn answer(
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

#[allow(clippy::too_many_arguments)]
pub(super) fn declared_lists(declared: &Declared) -> (Vec<&str>, Vec<&str>, Vec<(&str, &str)>) {
    let names = declared.declare.iter().map(String::as_str).collect();
    let source = declared.source.iter().map(String::as_str).collect();
    let ini = declared
        .ini
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    (names, source, ini)
}

pub(super) fn list_tests(
    options: &Options,
    runner: &Runner,
    bootstrap: Option<&Path>,
    declared: &Declared,
    selection: Option<&str>,
    files: &[String],
    kind: ListKind,
) -> Result<u8, String> {
    let (names, source, ini) = declared_lists(declared);
    let excluded: Vec<&str> = options.exclude_filter.iter().map(String::as_str).collect();
    let mut entries: Vec<Value> = Vec::new();
    for file in files {
        let asked = Asked {
            filter: options.filter.as_deref(),
            exclude: &excluded,
            coverage: None,
            observe: None,
            memo: None,
            selection,
            repeat: 1,
            retries: 0,
            stop_on_failure: false,
            shard: None,
            list_only: true,
            line: options.line,
            ini: &[],
        };
        let declarations = Declarations {
            names: &names,
            source: &source,
            ini: &ini,
            browser: declared.browser.as_deref(),
        };
        let output = runner
            .command(
                &options.php,
                &options.root,
                bootstrap,
                &declarations,
                &asked,
                file,
            )
            .output()
            .map_err(|e| format!("{} did not start: {e}", options.php))?;
        if !output.status.success() {
            return Err(format!(
                "listing {file}: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            if line.trim().is_empty() {
                continue;
            }
            let entry: Value =
                serde_json::from_str(line).map_err(|e| format!("listing {file}: {e}"))?;
            entries.push(entry);
        }
    }
    match kind {
        ListKind::Json => {
            let document = serde_json::json!({"version": 1, "tests": entries});
            println!(
                "{}",
                serde_json::to_string_pretty(&document).map_err(|e| e.to_string())?
            );
        }
        ListKind::Files => {
            let mut seen = BTreeSet::new();
            for entry in &entries {
                if let Some(file) = entry["file"].as_str()
                    && seen.insert(file.to_owned())
                {
                    println!("{file}");
                }
            }
        }
        ListKind::Tests | ListKind::Ids => {
            for entry in &entries {
                if let Some(id) = entry["id"].as_str() {
                    println!("{id}");
                }
            }
        }
    }
    Ok(0)
}

pub(super) fn emit_suite_finish<W: Write>(
    stream: &mut Option<Writer<W>>,
    file: &str,
    counts: Map<String, Value>,
    left_out: u64,
) -> Result<(), String> {
    emit(
        stream,
        "suite:finish",
        [
            ("file", Value::from(file.to_owned())),
            ("counts", Value::Object(counts)),
            ("left_out", Value::from(left_out)),
        ],
    )
}

pub(super) fn run_start_payload(
    files: usize,
    jobs: usize,
    declared: &Declared,
) -> Vec<(&'static str, Value)> {
    vec![
        ("files", Value::from(files)),
        ("jobs", Value::from(jobs)),
        ("declared", Value::from(declared.to_string())),
    ]
}

pub(super) fn check_payload(check: &checks::Finished) -> Vec<(&'static str, Value)> {
    let mut payload = vec![
        ("name", Value::from(check.name.clone())),
        ("outcome", Value::from(check.outcome)),
        ("duration", Value::from(check.duration)),
    ];
    if !check.reason.is_empty() {
        payload.push(("reason", Value::from(check.reason.clone())));
    }
    payload
}

pub(super) fn emit<W: Write, K: AsRef<str>>(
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
pub(super) struct Tally {
    pub(super) counts: BTreeMap<String, u64>,
    /// Tests the filter left out.
    pub(super) left_out: u64,
    /// Tests that neither passed nor skipped: id, outcome, message.
    pub(super) noted: Vec<(String, String, String)>,
    /// Files whose runner did not end with 0: file, code, stderr.
    pub(super) broken: Vec<(String, Option<i32>, String)>,
    /// What runners that ended well wrote to stderr: file, text.
    pub(super) said: Vec<(String, String)>,
    pub(super) strays: Vec<(String, String)>,
}

impl Tally {
    pub(super) fn event(&mut self, frame: Frame) {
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

    pub(super) fn finished(&mut self, id: String, outcome: String, message: String) {
        *self.counts.entry(outcome.clone()).or_default() += 1;
        if !matches!(outcome.as_str(), "pass" | "skip" | "cached") {
            self.noted.push((id, outcome, message));
        }
    }

    pub(super) fn ended(&mut self, file: String, code: Option<i32>, stderr: String) {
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
    pub(super) fn exit_code(&self) -> u8 {
        let defect = self
            .counts
            .keys()
            .any(|name| rules().outcome(name).is_none_or(|outcome| outcome.defect));
        u8::from(defect || !self.broken.is_empty())
    }

    pub(super) fn report(
        &mut self,
        out: &mut impl Write,
        files: usize,
        duration: f64,
    ) -> io::Result<()> {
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
