//! The browser tier: crucible drives Chromium through the project's own
//! Playwright, `node_modules/.bin/playwright run-driver`, and answers the
//! address the pages load from. A page's request goes to the runner of the
//! test that opened it, which serves it with the declared handler in the
//! test's process, so the page sees whatever the test faked.
//!
//! One driver and one Chromium serve the whole run, started at the first
//! visit. Each test file has a [`Session`]: its own address, a server on an
//! ephemeral port of 127.0.0.1, and a browser context per visit, closed when
//! its test ends.
//!
//! The runner asks with `browser:ask` and waits for one line: `{"ok": ...}`
//! or `{"error": "..."}`. While it waits, each request a page makes reaches it
//! as a line `{"request": ...}`, and it answers that with `browser:response`
//! (`runner/src/Binary.php`). The driver speaks Playwright's protocol: each
//! message a 4-byte little-endian length and a JSON object.

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::browser_a11y;
use crate::browser_cdp;
use crate::declared::BrowserBackend;
/// How long the driver may take to answer one call.
const REPLY: Duration = Duration::from_secs(120);
/// How long a page's request waits for its runner.
const SERVE: Duration = Duration::from_secs(120);
/// How long an element or a navigation is waited for, in ms.
const WAIT_MS: u64 = 5_000;
/// How long Chromium may take to start, in ms.
const LAUNCH_MS: u64 = 180_000;

type Reply = Result<Value, String>;

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// What the driver said about one context: the requests its pages started
/// and ended, and the errors their scripts did not catch.
#[derive(Default)]
struct Records {
    started: usize,
    ended: usize,
    errors: Vec<String>,
}

/// One `playwright run-driver`, its replies matched to their calls by id.
struct Connection {
    stdin: Mutex<ChildStdin>,
    child: Mutex<Child>,
    next: AtomicU64,
    waiting: Mutex<HashMap<u64, mpsc::Sender<Reply>>>,
    /// Each remote object's initializer, by guid.
    objects: Mutex<HashMap<String, Value>>,
    /// By the guid of the context the events arrived on.
    records: Mutex<HashMap<String, Records>>,
    /// Why the driver is gone, once it is.
    gone: Mutex<Option<String>>,
}

impl Connection {
    fn call(&self, guid: &str, method: &str, params: Value) -> Reply {
        if let Some(why) = lock(&self.gone).clone() {
            return Err(why);
        }
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let (tx, rx) = mpsc::channel();
        lock(&self.waiting).insert(id, tx);
        let message =
            json!({"id": id, "guid": guid, "method": method, "params": params, "metadata": {}});
        let bytes = serde_json::to_vec(&message).expect("a call serializes");
        let written = {
            let mut stdin = lock(&self.stdin);
            let length = u32::try_from(bytes.len())
                .expect("a call fits in 4 GiB")
                .to_le_bytes();
            stdin
                .write_all(&length)
                .and_then(|()| stdin.write_all(&bytes))
                .and_then(|()| stdin.flush())
        };
        if let Err(e) = written {
            lock(&self.waiting).remove(&id);
            return Err(format!("the Playwright driver did not take {method}: {e}"));
        }
        match rx.recv_timeout(REPLY) {
            Ok(reply) => reply,
            Err(_) => {
                lock(&self.waiting).remove(&id);
                Err(format!(
                    "the Playwright driver did not answer {method} in {} s",
                    REPLY.as_secs()
                ))
            }
        }
    }

    /// The guid an object's initializer names under `field`.
    fn referenced(&self, guid: &str, field: &str) -> Result<String, String> {
        lock(&self.objects)
            .get(guid)
            .and_then(|initializer| initializer.get(field))
            .and_then(|object| object.get("guid"))
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| format!("the driver named no {field} for {guid}"))
    }

    /// Reads the driver until it ends: replies go to their calls, objects
    /// and records are kept.
    fn read(&self, mut out: impl Read) {
        let why = loop {
            let mut length = [0u8; 4];
            if let Err(e) = out.read_exact(&mut length) {
                break format!("the Playwright driver ended: {e}");
            }
            let mut bytes = vec![0u8; u32::from_le_bytes(length) as usize];
            if let Err(e) = out.read_exact(&mut bytes) {
                break format!("the Playwright driver ended mid-message: {e}");
            }
            let Ok(message) = serde_json::from_slice::<Value>(&bytes) else {
                continue;
            };
            self.take(&message);
        };
        *lock(&self.gone) = Some(why.clone());
        for (_, waiting) in lock(&self.waiting).drain() {
            let _ = waiting.send(Err(why.clone()));
        }
    }

    fn take(&self, message: &Value) {
        if let Some(id) = message.get("id").and_then(Value::as_u64) {
            let reply = match message.get("error") {
                Some(error) => Err(error
                    .pointer("/error/message")
                    .or_else(|| error.get("message"))
                    .and_then(Value::as_str)
                    .map_or_else(|| error.to_string(), str::to_owned)),
                None => Ok(message.get("result").cloned().unwrap_or_else(|| json!({}))),
            };
            if let Some(waiting) = lock(&self.waiting).remove(&id) {
                let _ = waiting.send(reply);
            }
            return;
        }
        let guid = message
            .get("guid")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        match message
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_default()
        {
            "__create__" => {
                if let Some(created) = params.get("guid").and_then(Value::as_str) {
                    let initializer = params
                        .get("initializer")
                        .cloned()
                        .unwrap_or_else(|| json!({}));
                    lock(&self.objects).insert(created.to_owned(), initializer);
                }
            }
            "__dispose__" => {
                lock(&self.objects).remove(guid);
            }
            "request" => {
                lock(&self.records)
                    .entry(guid.to_owned())
                    .or_default()
                    .started += 1
            }
            "requestFinished" | "requestFailed" => {
                lock(&self.records)
                    .entry(guid.to_owned())
                    .or_default()
                    .ended += 1
            }
            "pageError" => {
                let error = params
                    .pointer("/error/error/message")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown error");
                lock(&self.records)
                    .entry(guid.to_owned())
                    .or_default()
                    .errors
                    .push(error.to_owned());
            }
            _ => {}
        }
    }
}

/// The run's driver and its Chromium.
struct Driver {
    connection: Arc<Connection>,
    browser: String,
}

impl Driver {
    fn start(root: &Path, headed: bool, devtools: bool) -> Result<Self, String> {
        let binary = root.join("node_modules/.bin/playwright");
        if !binary.is_file() {
            return Err(format!(
                "the browser needs Playwright, and {} is not there",
                binary.display()
            ));
        }
        let mut child = Command::new(&binary)
            .arg("run-driver")
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| format!("{} run-driver did not start: {e}", binary.display()))?;
        let stdin = child.stdin.take().expect("stdin is piped");
        let stdout = child.stdout.take().expect("stdout is piped");
        let connection = Arc::new(Connection {
            stdin: Mutex::new(stdin),
            child: Mutex::new(child),
            next: AtomicU64::new(0),
            waiting: Mutex::new(HashMap::new()),
            objects: Mutex::new(HashMap::new()),
            records: Mutex::new(HashMap::new()),
            gone: Mutex::new(None),
        });
        let reader = Arc::clone(&connection);
        thread::spawn(move || reader.read(stdout));

        let started = connection.call("", "initialize", json!({"sdkLanguage": "javascript"}))?;
        let playwright = started
            .pointer("/playwright/guid")
            .and_then(Value::as_str)
            .ok_or("the driver announced no Playwright")?;
        let chromium = connection.referenced(playwright, "chromium")?;
        let launched = connection.call(
            &chromium,
            "launch",
            json!({
                "timeout": LAUNCH_MS,
                "headless": !headed,
                "devtools": devtools,
            }),
        )?;
        let browser = launched
            .pointer("/browser/guid")
            .and_then(Value::as_str)
            .ok_or("launch returned no browser")?
            .to_owned();
        Ok(Self {
            connection,
            browser,
        })
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        let _ = self.connection.call(&self.browser, "close", json!({}));
        let mut child = lock(&self.connection.child);
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// The run's browser: started at the first visit of any file, closed at
/// the run's end.
pub struct Browsers {
    root: PathBuf,
    driver: Mutex<Option<Result<Arc<Driver>, String>>>,
    backend: BrowserBackend,
    executable: Option<PathBuf>,
    headed: bool,
    devtools: bool,
    endpoint: Option<String>,
    cdp: Mutex<Option<Result<Arc<browser_cdp::Driver>, String>>>,
}

fn env_flag(name: &str) -> bool {
    std::env::var(name).ok().is_some_and(|value| {
        matches!(
            value.to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        )
    })
}

impl Browsers {
    pub fn new(
        root: &Path,
        backend: BrowserBackend,
        executable: Option<&str>,
        headed: bool,
        devtools: bool,
        endpoint: Option<&str>,
    ) -> Self {
        let executable = executable.map(|path| {
            let path = Path::new(path);
            if path.is_absolute() || path.components().count() == 1 {
                path.to_owned()
            } else {
                root.join(path)
            }
        });
        let devtools = devtools || env_flag("CRUCIBLE_BROWSER_DEVTOOLS");
        let headed = headed || devtools || env_flag("CRUCIBLE_BROWSER_HEADED");
        Self {
            root: root.to_owned(),
            driver: Mutex::new(None),
            backend,
            executable,
            headed,
            devtools,
            endpoint: endpoint.map(str::to_owned),
            cdp: Mutex::new(None),
        }
    }

    fn driver(&self) -> Result<Arc<Driver>, String> {
        lock(&self.driver)
            .get_or_insert_with(|| {
                Driver::start(&self.root, self.headed, self.devtools).map(Arc::new)
            })
            .clone()
    }

    pub fn close(&self) {
        lock(&self.driver).take();
        lock(&self.cdp).take();
    }

    fn cdp(&self) -> Result<Arc<browser_cdp::Driver>, String> {
        lock(&self.cdp)
            .get_or_insert_with(|| {
                browser_cdp::Driver::start(
                    self.executable.as_deref(),
                    self.headed,
                    self.devtools,
                    self.endpoint.as_deref(),
                )
                .map(Arc::new)
            })
            .clone()
    }
}

/// One page of a session: its context and its main frame.
struct Page {
    context: String,
    frame: String,
}

/// One test file's browser: its address, its pages, and the requests they
/// wait to have served.
pub struct Session {
    inner: Arc<Inner>,
}

struct Inner {
    browsers: Arc<Browsers>,
    /// The runner's stdin: answers and requests, a line each.
    runner: Arc<Mutex<Option<ChildStdin>>>,
    server: Mutex<Option<Server>>,
    pages: Mutex<HashMap<String, Page>>,
    cdp_pages: Mutex<HashMap<String, Arc<browser_cdp::Page>>>,
    contexts: Mutex<Vec<String>>,
    /// Requests waiting for the runner's `browser:response`, by id.
    serving: Mutex<HashMap<u64, mpsc::Sender<Value>>>,
    next: AtomicU64,
}

/// The address a session's pages load from.
struct Server {
    base: String,
    stop: Arc<AtomicBool>,
    port: u16,
}

impl Session {
    pub fn new(browsers: Arc<Browsers>, runner: Arc<Mutex<Option<ChildStdin>>>) -> Self {
        Self {
            inner: Arc::new(Inner {
                browsers,
                runner,
                server: Mutex::new(None),
                pages: Mutex::new(HashMap::new()),
                cdp_pages: Mutex::new(HashMap::new()),
                contexts: Mutex::new(Vec::new()),
                serving: Mutex::new(HashMap::new()),
                next: AtomicU64::new(0),
            }),
        }
    }

    /// Does what the runner asked on a thread of its own, so its pages'
    /// requests reach it meanwhile, and answers it.
    pub fn ask(&self, payload: Map<String, Value>) {
        let inner = Arc::clone(&self.inner);
        thread::spawn(move || {
            let answer = match inner.answer(&payload) {
                Ok(value) => json!({"ok": value}),
                Err(why) => json!({"error": why}),
            };
            inner.line(&answer);
        });
    }

    /// The runner's answer to one of its pages' requests.
    pub fn respond(&self, payload: Map<String, Value>) {
        let id = payload
            .get("id")
            .and_then(Value::as_u64)
            .unwrap_or_default();
        if let Some(waiting) = lock(&self.inner.serving).remove(&id) {
            let _ = waiting.send(Value::Object(payload));
        }
    }

    /// Closes what the file left open; a request still waiting is answered
    /// that its runner is gone.
    pub fn close(&self) {
        let _ = self.inner.end();
        if let Some(server) = lock(&self.inner.server).take() {
            server.stop.store(true, Ordering::SeqCst);
            let _ = TcpStream::connect(("127.0.0.1", server.port));
        }
        lock(&self.inner.serving).clear();
    }
}

impl Inner {
    fn line(&self, value: &Value) {
        if let Some(stdin) = lock(&self.runner).as_mut() {
            let mut line = serde_json::to_vec(value).expect("a line serializes");
            line.push(b'\n');
            let _ = stdin.write_all(&line).and_then(|()| stdin.flush());
        }
    }

    fn answer(self: &Arc<Self>, payload: &Map<String, Value>) -> Reply {
        let text = |field: &str| {
            payload
                .get(field)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        if text("op") == "pause" {
            let milliseconds = payload
                .get("milliseconds")
                .and_then(Value::as_u64)
                .ok_or("pause needs a non-negative integer number of milliseconds")?;
            if milliseconds > 300_000 {
                return Err("pause is capped at 300000 ms".to_owned());
            }
            thread::sleep(Duration::from_millis(milliseconds));
            return Ok(json!({}));
        }
        if self.browsers.backend == BrowserBackend::Cdp {
            return self.answer_cdp(payload);
        }
        match text("op").as_str() {
            "visit" => self.visit(&text("url")),
            "call" => {
                let (driver, page) = self.page(&text("page"))?;
                let target = if text("on") == "frame" {
                    page.frame
                } else {
                    text("page")
                };
                let method = text("method");
                let params = payload.get("params").cloned().unwrap_or_else(|| json!({}));
                if method == "emulateMedia" || method == "focusTrail" || method == "keyboardPress" {
                    return Err(format!(
                        "{method} needs the native CDP browser backend (backend = \"cdp\")"
                    ));
                }
                if let Some(expression) = browser_a11y::fallback_expression(&method, &params)? {
                    let result = driver.connection.call(
                        &target,
                        "evaluateExpression",
                        json!({
                            "expression": expression,
                            "isFunction": false,
                            "arg": {"value": {"v": "undefined"}, "handles": []},
                        }),
                    )?;
                    let value = result
                        .get("value")
                        .map(browser_a11y::decode_playwright_value)
                        .unwrap_or(Value::Null);
                    return Ok(json!({"result": value}));
                }
                let result = driver.connection.call(&target, &method, params)?;
                Ok(json!({"result": result}))
            }
            "idle" => {
                let quiet = payload.get("quiet").and_then(Value::as_f64).unwrap_or(0.25);
                let timeout = payload
                    .get("timeout")
                    .and_then(Value::as_f64)
                    .unwrap_or(5.0);
                self.idle(&text("page"), quiet, timeout)
            }
            "wait" => {
                let expression = text("expression");
                let timeout = payload
                    .get("timeout")
                    .and_then(Value::as_u64)
                    .unwrap_or(5_000);
                self.wait_for_script(&text("page"), &expression, timeout)
            }
            "errors" => {
                let (driver, page) = self.page(&text("page"))?;
                settle(&driver, &page.frame)?;
                let records = lock(&driver.connection.records);
                let errors = records
                    .get(&page.context)
                    .map(|records| records.errors.clone())
                    .unwrap_or_default();
                Ok(json!({"errors": errors}))
            }
            "end" => self.end(),
            other => Err(format!("crucible drives no browser call named {other:?}")),
        }
    }

    fn answer_cdp(self: &Arc<Self>, payload: &Map<String, Value>) -> Reply {
        let op = payload
            .get("op")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if op == "end" {
            return self.end();
        }
        let driver = self.browsers.cdp()?;
        if op == "visit" {
            let base = self.serve()?;
            let url = payload
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let address = if url.contains("://") {
                url.to_owned()
            } else {
                format!("{base}/{}", url.trim_start_matches('/'))
            };
            let page = Arc::new(driver.open()?);
            let id = format!("cdp-{}", self.next.fetch_add(1, Ordering::Relaxed));
            if let Err(error) = driver.navigate(&page, &address) {
                return match driver.close_page(&page) {
                    Ok(()) => Err(error),
                    Err(close) => Err(format!(
                        "{error}; closing the browser context failed: {close}"
                    )),
                };
            }
            lock(&self.cdp_pages).insert(id.clone(), page);
            return Ok(json!({"page": id}));
        }
        let id = payload
            .get("page")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let page = lock(&self.cdp_pages)
            .get(id)
            .cloned()
            .ok_or_else(|| format!("the page {id} is closed: its test ended"))?;
        match op {
            "call" => {
                let method = payload
                    .get("method")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let params = payload.get("params").cloned().unwrap_or_else(|| json!({}));
                Ok(json!({"result": driver.call_page(&page, method, &params)?}))
            }
            "errors" => Ok(json!({"errors": driver.errors(&page)?})),
            "idle" => {
                let quiet = payload.get("quiet").and_then(Value::as_f64).unwrap_or(0.25);
                let timeout = payload
                    .get("timeout")
                    .and_then(Value::as_f64)
                    .unwrap_or(5.0);
                driver.idle(&page, quiet, timeout)?;
                Ok(json!({}))
            }
            "wait" => {
                let expression = payload
                    .get("expression")
                    .and_then(Value::as_str)
                    .ok_or("wait needs an expression")?;
                let timeout = payload
                    .get("timeout")
                    .and_then(Value::as_u64)
                    .unwrap_or(5_000);
                driver.wait_for_script(&page, expression, timeout)?;
                Ok(json!({}))
            }
            _ => Err(format!("crucible drives no browser call named {op:?}")),
        }
    }

    fn visit(self: &Arc<Self>, url: &str) -> Reply {
        let driver = self.browsers.driver()?;
        let base = self.serve()?;
        let connection = &driver.connection;
        let created = connection.call(
            &driver.browser,
            "newContext",
            json!({"noDefaultViewport": false}),
        )?;
        let context = created
            .pointer("/context/guid")
            .and_then(Value::as_str)
            .ok_or("newContext returned no context")?
            .to_owned();
        lock(&self.contexts).push(context.clone());
        let opened = connection.call(&context, "newPage", json!({}))?;
        let page = opened
            .pointer("/page/guid")
            .and_then(Value::as_str)
            .ok_or("newPage returned no page")?
            .to_owned();
        let frame = connection.referenced(&page, "mainFrame")?;
        // Page errors arrive on the context without a subscription.
        // Subscribe before the first request, so none goes uncounted.
        for event in ["console", "request", "requestFinished", "requestFailed"] {
            connection.call(
                &page,
                "updateSubscription",
                json!({"event": event, "enabled": true}),
            )?;
        }
        lock(&self.pages).insert(
            page.clone(),
            Page {
                context,
                frame: frame.clone(),
            },
        );
        let address = if url.contains("://") {
            url.to_owned()
        } else {
            format!("{base}/{}", url.trim_start_matches('/'))
        };
        connection.call(
            &frame,
            "goto",
            json!({"url": address, "waitUntil": "load", "timeout": WAIT_MS}),
        )?;
        Ok(json!({"page": page}))
    }

    /// Until no request the page's context started is open, and none has
    /// been for `quiet` seconds.
    fn idle(&self, page: &str, quiet: f64, timeout: f64) -> Reply {
        let (driver, page) = self.page(page)?;
        let deadline = Instant::now() + Duration::from_secs_f64(timeout);
        let mut quiet_since: Option<Instant> = None;
        loop {
            settle(&driver, &page.frame)?;
            let open = lock(&driver.connection.records)
                .get(&page.context)
                .map_or(0, |records| records.started.saturating_sub(records.ended));
            if open == 0 {
                let since = *quiet_since.get_or_insert_with(Instant::now);
                if since.elapsed().as_secs_f64() >= quiet {
                    return Ok(json!({}));
                }
            } else {
                quiet_since = None;
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "The page never went quiet: {open} request(s) still in flight after {timeout:.1}s."
                ));
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// Polls an expression on the page until it is truthy or the time runs out.
    fn wait_for_script(&self, page: &str, expression: &str, timeout_ms: u64) -> Reply {
        let (driver, page) = self.page(page)?;
        let started = Instant::now();
        let deadline = started + Duration::from_millis(timeout_ms);
        let expression = format!("Boolean(({expression}))");
        loop {
            let result = driver.connection.call(
                &page.frame,
                "evaluateExpression",
                json!({
                    "expression": expression.clone(),
                    "isFunction": false,
                    "arg": {"value": {"v": "undefined"}, "handles": []},
                }),
            )?;
            let value = result
                .get("value")
                .map(browser_a11y::decode_playwright_value)
                .unwrap_or(Value::Null);
            if value == Value::Bool(true) {
                return Ok(json!({}));
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(format!(
                    "condition did not hold within {:.1} s",
                    timeout_ms as f64 / 1000.0
                ));
            }
            thread::sleep((deadline - now).min(Duration::from_millis(25)));
        }
    }

    /// Closes every context the session opened.
    fn end(&self) -> Reply {
        if self.browsers.backend == BrowserBackend::Cdp {
            let pages = std::mem::take(&mut *lock(&self.cdp_pages));
            if !pages.is_empty() {
                let driver = self.browsers.cdp()?;
                let mut errors = Vec::new();
                for page in pages.values() {
                    if let Err(error) = driver.close_page(page) {
                        errors.push(error);
                    }
                }
                if !errors.is_empty() {
                    return Err(errors.join("; "));
                }
            }
            return Ok(json!({}));
        }
        let contexts: Vec<String> = lock(&self.contexts).drain(..).collect();
        lock(&self.pages).clear();
        if contexts.is_empty() {
            return Ok(json!({}));
        }
        let driver = self.browsers.driver()?;
        for context in contexts {
            let _ = driver.connection.call(&context, "close", json!({}));
            lock(&driver.connection.records).remove(&context);
        }
        Ok(json!({}))
    }

    fn page(&self, guid: &str) -> Result<(Arc<Driver>, Page), String> {
        let driver = self.browsers.driver()?;
        let pages = lock(&self.pages);
        let page = pages
            .get(guid)
            .ok_or_else(|| format!("the page {guid} is closed: its test ended"))?;
        Ok((
            Arc::clone(&driver),
            Page {
                context: page.context.clone(),
                frame: page.frame.clone(),
            },
        ))
    }

    /// The session's address, its server started the first time.
    fn serve(self: &Arc<Self>) -> Result<String, String> {
        let mut server = lock(&self.server);
        if let Some(running) = server.as_ref() {
            return Ok(running.base.clone());
        }
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .map_err(|e| format!("the page server did not start: {e}"))?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let stop = Arc::new(AtomicBool::new(false));
        let base = format!("http://127.0.0.1:{port}");
        let inner = Arc::downgrade(self);
        let stopped = Arc::clone(&stop);
        thread::spawn(move || {
            for stream in listener.incoming() {
                if stopped.load(Ordering::SeqCst) {
                    break;
                }
                let (Ok(stream), Some(inner)) = (stream, inner.upgrade()) else {
                    continue;
                };
                thread::spawn(move || inner.request(stream));
            }
        });
        *server = Some(Server {
            base: base.clone(),
            stop,
            port,
        });
        Ok(base)
    }

    /// One connection: requests kept alive as HTTP/1.1 allows, each static
    /// public file served directly and everything else sent to the runner.
    fn request(&self, stream: TcpStream) {
        let Ok(read_half) = stream.try_clone() else {
            return;
        };
        let mut reader = BufReader::new(read_half);
        let mut writes = stream;
        loop {
            let request = match read_request(&mut reader) {
                Ok(Some(request)) => request,
                _ => break,
            };
            let close = request
                .headers
                .get("connection")
                .and_then(Value::as_str)
                .is_some_and(|value| value.to_ascii_lowercase().contains("close"));
            let head_request = request.method.eq_ignore_ascii_case("HEAD");
            let response = self
                .static_response(&request)
                .unwrap_or_else(|| self.forward(&request));
            if response.write(&mut writes, !close, head_request).is_err() || close {
                break;
            }
        }
    }

    /// Public files (`public/build/assets/app.js`, `/favicon.ico`, ...) as a
    /// web server serves them, without a base64 round trip through the test.
    fn static_response(&self, request: &Request) -> Option<Response> {
        if !request.method.eq_ignore_ascii_case("GET")
            && !request.method.eq_ignore_ascii_case("HEAD")
        {
            return None;
        }
        let raw = request.uri.split(['?', '#']).next().unwrap_or_default();
        if !raw.starts_with('/') || raw.contains('\\') || raw.contains('\0') {
            return None;
        }
        let path = decode_path(raw)?;
        let public = std::fs::canonicalize(self.browsers.root.join("public")).ok()?;
        let mut relative = std::path::PathBuf::new();
        for part in path.split('/') {
            if part.is_empty() {
                continue;
            }
            if part == "."
                || part == ".."
                || part.starts_with('.')
                || part.contains('\\')
                || part.contains('\0')
            {
                return None;
            }
            relative.push(part);
        }
        if relative.as_os_str().is_empty() {
            return None;
        }
        if relative
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "php" | "phtml"))
        {
            return None;
        }
        let candidate = std::fs::canonicalize(public.join(&relative)).ok()?;
        if !candidate.starts_with(&public) || !candidate.is_file() {
            return None;
        }
        let body = std::fs::read(&candidate).ok()?;
        Some(Response::file(content_type(&candidate), body))
    }

    /// A request sent to the runner, and its answer.
    fn forward(&self, request: &Request) -> Response {
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let (tx, rx) = mpsc::channel();
        lock(&self.serving).insert(id, tx);
        self.line(&json!({"request": {
            "id": id,
            "method": request.method,
            "uri": request.uri,
            "headers": request.headers,
            "body": base64::encode(&request.body),
        }}));
        match rx.recv_timeout(SERVE) {
            Ok(response) => Response::from(&response),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                lock(&self.serving).remove(&id);
                Response::text(504, "the test did not answer the page's request in time")
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                Response::text(502, "the test that opened the page has ended")
            }
        }
    }
}

/// One round trip to the page, so the events it raised before are read.
fn settle(driver: &Driver, frame: &str) -> Result<(), String> {
    driver
        .connection
        .call(frame, "evaluateExpression", json!({"expression": "void 0", "isFunction": false, "arg": {"value": {"v": "undefined"}, "handles": []}}))
        .map(drop)
}

struct Request {
    method: String,
    uri: String,
    headers: Map<String, Value>,
    body: Vec<u8>,
}

/// One HTTP/1.1 request: its line, its headers, and a body as long as
/// Content-Length says. None when the connection closes first.
fn read_request(reader: &mut impl BufRead) -> io::Result<Option<Request>> {
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
        return Ok(None);
    }
    let mut parts = line.split_whitespace();
    let (Some(method), Some(uri)) = (parts.next(), parts.next()) else {
        return Ok(None);
    };
    let (method, uri) = (method.to_owned(), uri.to_owned());
    let mut headers = Map::new();
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        let header = line.trim_end();
        if header.is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), Value::from(value.trim()));
        }
    }
    let length = headers
        .get("content-length")
        .and_then(Value::as_str)
        .and_then(|n| n.parse().ok())
        .unwrap_or(0usize);
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body)?;
    Ok(Some(Request {
        method,
        uri,
        headers,
        body,
    }))
}

struct Response {
    status: u16,
    content_type: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Response {
    fn text(status: u16, body: &str) -> Self {
        Self {
            status,
            content_type: "text/plain; charset=utf-8".to_owned(),
            headers: Vec::new(),
            body: body.as_bytes().to_vec(),
        }
    }

    fn file(content_type: &str, body: Vec<u8>) -> Self {
        Self {
            status: 200,
            content_type: content_type.to_owned(),
            headers: Vec::new(),
            body,
        }
    }

    fn from(payload: &Value) -> Self {
        let headers = payload
            .get("headers")
            .and_then(Value::as_object)
            .map(|headers| {
                headers
                    .iter()
                    .filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_owned())))
                    .collect()
            })
            .unwrap_or_default();
        Self {
            status: payload
                .get("status")
                .and_then(Value::as_u64)
                .and_then(|s| u16::try_from(s).ok())
                .unwrap_or(500),
            content_type: payload
                .get("contentType")
                .and_then(Value::as_str)
                .unwrap_or("text/html; charset=utf-8")
                .to_owned(),
            headers,
            body: base64::decode(
                payload
                    .get("body")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
            )
            .unwrap_or_default(),
        }
    }

    /// The response, its length known: the framing is the server's, so a
    /// handler's own is left out.
    fn write(&self, out: &mut impl Write, keep_alive: bool, head_request: bool) -> io::Result<()> {
        let mut head = format!(
            "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: {}\r\n",
            self.status,
            if self.status < 400 { "OK" } else { "Error" },
            self.content_type,
            self.body.len(),
            if keep_alive { "keep-alive" } else { "close" }
        );
        for (name, value) in &self.headers {
            if ![
                "connection",
                "transfer-encoding",
                "content-length",
                "content-type",
            ]
            .contains(&name.to_ascii_lowercase().as_str())
            {
                head.push_str(&format!("{name}: {value}\r\n"));
            }
        }
        head.push_str("\r\n");
        out.write_all(head.as_bytes())?;
        if !head_request {
            out.write_all(&self.body)?;
        }
        out.flush()
    }
}

fn content_type(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "wasm" => "application/wasm",
        "txt" => "text/plain; charset=utf-8",
        "xml" => "application/xml",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

fn decode_path(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = raw.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Bodies cross the runner's lines as base64, RFC 4648 with padding.
mod base64 {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    pub fn encode(bytes: &[u8]) -> String {
        let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
        for chunk in bytes.chunks(3) {
            let n = chunk
                .iter()
                .enumerate()
                .fold(0u32, |n, (i, byte)| n | (u32::from(*byte) << (16 - 8 * i)));
            for i in 0..4 {
                if i <= chunk.len() {
                    out.push(char::from(ALPHABET[(n >> (18 - 6 * i)) as usize & 63]));
                } else {
                    out.push('=');
                }
            }
        }
        out
    }

    /// Each byte's value in the alphabet, 255 for none.
    const VALUES: [u8; 256] = {
        let mut values = [255u8; 256];
        let mut i = 0;
        while i < 64 {
            values[ALPHABET[i] as usize] = i as u8;
            i += 1;
        }
        values
    };

    pub fn decode(text: &str) -> Option<Vec<u8>> {
        let text = text.trim_end_matches('=');
        let mut out = Vec::with_capacity(text.len() * 3 / 4);
        let mut n = 0u32;
        let mut bits = 0;
        for byte in text.bytes() {
            let value = VALUES[usize::from(byte)];
            if value == 255 {
                return None;
            }
            n = ((n << 6) | u32::from(value)) & 0x00ff_ffff;
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                out.push(u8::try_from((n >> bits) & 0xff).ok()?);
            }
        }
        Some(out)
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn round_trips_every_tail_length() {
            for text in ["", "f", "fo", "foo", "foob", "fooba", "foobar"] {
                let encoded = super::encode(text.as_bytes());
                assert_eq!(
                    super::decode(&encoded).as_deref(),
                    Some(text.as_bytes()),
                    "{encoded}"
                );
            }
            assert_eq!(super::encode(b"foobar"), "Zm9vYmFy");
            assert_eq!(super::encode(b"fo"), "Zm8=");
        }
    }
}
