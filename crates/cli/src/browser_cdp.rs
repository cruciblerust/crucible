//! Chromium's DevTools transport for the PHP browser runner.

use std::collections::HashSet;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use cdp_lite::client::CdpClient;
use serde_json::{Value, json};

use crate::browser::lock;

const TIMEOUT: Duration = Duration::from_secs(30);

pub(crate) const SELECTOR_JS: &str = include_str!("browser_selectors.js");

#[derive(Default)]
struct Events {
    requests: HashSet<String>,
    last_request_activity: Option<Instant>,
    errors: Vec<String>,
    loads: u64,
    dom_loaded: u64,
    markers: HashSet<String>,
    failure: Option<String>,
}

/// What a page's event listener changes and the threads waiting on the page watch.
struct Shared {
    events: Mutex<Events>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Events> {
        lock(&self.events)
    }

    fn notify(&self) {
        self.changed.notify_all();
    }

    fn wait<'a>(&self, guard: MutexGuard<'a, Events>, timeout: Duration) -> MutexGuard<'a, Events> {
        match self.changed.wait_timeout(guard, timeout) {
            Ok((guard, _)) => guard,
            Err(poisoned) => poisoned.into_inner().0,
        }
    }
}

struct World {
    context: i64,
}

pub struct Page {
    context: String,
    session: String,
    shared: Arc<Shared>,
    /// The isolated world used for event barriers, reused until navigation.
    world: Mutex<Option<World>>,
    /// The DOM mutation version the accessibility metadata was painted for.
    ax_version: Mutex<Option<u64>>,
    listener: tokio::task::JoinHandle<()>,
}

impl Page {
    pub(crate) fn ax_version(&self) -> Option<u64> {
        *lock(&self.ax_version)
    }

    pub(crate) fn set_ax_version(&self, version: Option<u64>) {
        *lock(&self.ax_version) = version;
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        self.listener.abort();
    }
}
struct Process {
    child: Child,
    _profile: tempfile::TempDir,
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub struct Driver {
    runtime: tokio::runtime::Runtime,
    client: CdpClient,
    _process: Option<Process>,
}

impl Drop for Driver {
    fn drop(&mut self) {
        if self._process.is_some() {
            let _ = self
                .client
                .send_raw_command_no_reply("Browser.close", json!({}));
        }
    }
}

fn executable(configured: Option<&std::path::Path>) -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("CRUCIBLE_CHROME") {
        return Ok(path.into());
    }
    if let Some(path) = configured {
        return Ok(path.to_owned());
    }
    #[cfg(target_os = "macos")]
    {
        for path in [
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            "/Applications/Chromium.app/Contents/MacOS/Chromium",
            "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
            "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
            "/Applications/Vivaldi.app/Contents/MacOS/Vivaldi",
            "/Applications/Opera.app/Contents/MacOS/Opera",
        ] {
            if std::path::Path::new(path).is_file() {
                return Ok(path.into());
            }
        }
    }
    for path in std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()) {
        for name in [
            "google-chrome",
            "google-chrome-stable",
            "chromium",
            "chromium-browser",
            "microsoft-edge",
            "microsoft-edge-stable",
            "brave-browser",
            "brave",
            "vivaldi",
            "vivaldi-stable",
            "opera",
        ] {
            let candidate = path.join(name);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Err(
        "native browser needs a Chromium-based browser (Chrome, Chromium, Edge, Brave, Vivaldi or Opera) on PATH, or CRUCIBLE_CHROME or [php.browser] executable set to its path; Firefox does not speak CDP"
            .to_owned(),
    )
}

impl Driver {
    pub fn start(
        configured: Option<&std::path::Path>,
        headed: bool,
        devtools: bool,
        configured_endpoint: Option<&str>,
    ) -> Result<Self, String> {
        let endpoint = std::env::var("CRUCIBLE_CDP_ENDPOINT")
            .ok()
            .filter(|value| !value.is_empty())
            .or_else(|| configured_endpoint.map(str::to_owned));
        if let Some(endpoint) = endpoint {
            if !endpoint.starts_with("ws://") && !endpoint.starts_with("wss://") {
                return Err(format!(
                    "the CDP endpoint must be a ws:// or wss:// URL, got {endpoint:?}"
                ));
            }
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .map_err(|error| format!("could not start the CDP runtime: {error}"))?;
            let client = runtime
                .block_on(CdpClient::connect(&endpoint, TIMEOUT))
                .map_err(|error| {
                    format!("could not connect to the CDP endpoint {endpoint}: {error}")
                })?;
            return Ok(Self {
                runtime,
                client,
                _process: None,
            });
        }
        let profile = tempfile::Builder::new()
            .prefix("crucible-chromium-")
            .tempdir()
            .map_err(|error| format!("could not create the browser profile: {error}"))?;
        let binary = executable(configured)?;
        let mut command = Command::new(&binary);
        let mut args = vec![
            "--remote-debugging-port=0",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-background-networking",
            "--disable-component-update",
            "--disable-default-apps",
            "--disable-extensions",
            "--disable-sync",
            "--disable-breakpad",
            "--disable-client-side-phishing-detection",
            "--disable-popup-blocking",
            "--disable-features=Translate,MediaRouter,OptimizationHints,AcceptCHFrame",
            "--metrics-recording-only",
            "--mute-audio",
        ];
        if headed {
            args.push("--window-size=1280,720");
        } else {
            args.push("--headless");
        }
        if devtools && headed {
            args.push("--auto-open-devtools-for-tabs");
        }
        command
            .args(args)
            .arg(format!("--user-data-dir={}", profile.path().display()))
            .arg("about:blank")
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        if std::env::var_os("CRUCIBLE_CHROME_NO_SANDBOX").as_deref()
            == Some(std::ffi::OsStr::new("1"))
        {
            command.arg("--no-sandbox");
        }
        let mut child = command
            .spawn()
            .map_err(|error| format!("{} did not start: {error}", binary.display()))?;
        let stderr = child.stderr.take().ok_or("browser stderr was not piped")?;
        let process = Process {
            child,
            _profile: profile,
        };
        let (sender, receiver) = mpsc::sync_channel(1);
        thread::spawn(move || {
            let mut announced = false;
            let mut diagnostics = Vec::new();
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                if !announced && let Some(endpoint) = line.strip_prefix("DevTools listening on ") {
                    announced = true;
                    let _ = sender.send(Ok(endpoint.to_owned()));
                } else if !announced && diagnostics.len() < 12 {
                    diagnostics.push(line);
                }
            }
            if !announced {
                let _ = sender.send(Err(diagnostics.join("\n")));
            }
        });
        let endpoint = receiver
            .recv_timeout(TIMEOUT)
            .map_err(|error| format!("Chromium did not announce its debugging endpoint: {error}"))?
            .map_err(|details| {
                format!("Chromium exited before announcing its debugging endpoint: {details}")
            })?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|error| format!("could not start the CDP runtime: {error}"))?;
        let client = runtime
            .block_on(CdpClient::connect(&endpoint, TIMEOUT))
            .map_err(|error| format!("could not connect to Chromium: {error}"))?;
        Ok(Self {
            runtime,
            client,
            _process: Some(process),
        })
    }

    fn call(&self, session: Option<&str>, method: &str, params: Value) -> Result<Value, String> {
        let result = match session {
            Some(id) => self
                .runtime
                .block_on(self.client.send_raw_command_to_session(id, method, params)),
            None => self
                .runtime
                .block_on(self.client.send_raw_command(method, params)),
        }
        .map_err(|error| format!("Chromium {method}: {error}"))?;
        result
            .result
            .ok_or_else(|| format!("Chromium {method} returned no result"))
    }

    pub(crate) fn page_call(
        &self,
        page: &Page,
        method: &str,
        params: Value,
    ) -> Result<Value, String> {
        if let Some(failure) = &page.shared.lock().failure {
            return Err(failure.clone());
        }
        self.call(Some(&page.session), method, params)
    }

    /// Sends independent calls on one page at once, keeping their order.
    pub(crate) fn call_many_on(
        &self,
        page: &Page,
        calls: Vec<(String, Value)>,
    ) -> Vec<Result<Value, String>> {
        if let Some(failure) = &page.shared.lock().failure {
            return calls.iter().map(|_| Err(failure.clone())).collect();
        }
        let client = self.client.clone();
        let session = page.session.clone();
        self.runtime.block_on(async move {
            let mut results: Vec<Option<Result<Value, String>>> =
                (0..calls.len()).map(|_| None).collect();
            let mut tasks = tokio::task::JoinSet::new();
            for (index, (method, params)) in calls.into_iter().enumerate() {
                let client = client.clone();
                let session = session.clone();
                tasks.spawn(async move {
                    let result = client
                        .send_raw_command_to_session(&session, &method, params)
                        .await
                        .map_err(|error| format!("Chromium {method}: {error}"))
                        .and_then(|response| {
                            response
                                .result
                                .ok_or_else(|| format!("Chromium {method} returned no result"))
                        });
                    (index, result)
                });
            }
            while let Some(joined) = tasks.join_next().await {
                match joined {
                    Ok((index, result)) => results[index] = Some(result),
                    Err(error) => {
                        if let Some(slot) = results.iter_mut().find(|slot| slot.is_none()) {
                            *slot = Some(Err(format!("Chromium call failed: {error}")));
                        }
                    }
                }
            }
            results
                .into_iter()
                .map(|result| result.unwrap_or_else(|| Err("Chromium call failed".to_owned())))
                .collect()
        })
    }

    pub fn open(&self) -> Result<Page, String> {
        let context = self.call(None, "Target.createBrowserContext", json!({}))?;
        let context = field(&context, "browserContextId")?.to_owned();
        let result = self.open_in_context(&context);
        if result.is_err() {
            let _ = self.call(
                None,
                "Target.disposeBrowserContext",
                json!({"browserContextId": context}),
            );
        }
        result
    }

    fn open_in_context(&self, context: &str) -> Result<Page, String> {
        let target = self.call(
            None,
            "Target.createTarget",
            json!({"url":"about:blank","browserContextId":context}),
        )?;
        let target = field(&target, "targetId")?;
        let attached = self.call(
            None,
            "Target.attachToTarget",
            json!({"targetId":target,"flatten":true}),
        )?;
        let session = field(&attached, "sessionId")?.to_owned();
        let shared = Arc::new(Shared {
            events: Mutex::new(Events::default()),
            changed: Condvar::new(),
        });
        let mut receiver = self.client.subscribe();
        let saved = Arc::clone(&shared);
        let watched = session.clone();
        let listener = self.runtime.spawn(async move {
            loop {
                match receiver.recv().await {
                    Ok(event) if event.session_id.as_deref() == Some(&watched) => {
                        let params = event.params.unwrap_or(Value::Null);
                        let mut state = saved.lock();
                        let mut wake = false;
                        let mut stop = false;
                        match event.method.as_deref() {
                            Some("Network.requestWillBeSent") => {
                                if let Some(id) = params["requestId"].as_str() {
                                    state.requests.insert(id.to_owned());
                                    state.last_request_activity = Some(Instant::now());
                                    wake = true;
                                }
                            }
                            Some("Network.loadingFinished" | "Network.loadingFailed") => {
                                if let Some(id) = params["requestId"].as_str()
                                    && state.requests.remove(id)
                                {
                                    state.last_request_activity = Some(Instant::now());
                                    wake = true;
                                }
                            }
                            Some("Page.loadEventFired") => {
                                state.loads += 1;
                                wake = true;
                            }
                            Some("Page.domContentEventFired") => {
                                state.dom_loaded += 1;
                                wake = true;
                            }
                            Some("Runtime.bindingCalled") => {
                                if params["name"] == "__crucible_cdp_barrier"
                                    && let Some(marker) = params["payload"].as_str()
                                    && marker.starts_with("crucible-cdp-barrier-")
                                {
                                    state.markers.insert(marker.to_owned());
                                    wake = true;
                                }
                            }
                            Some("Runtime.exceptionThrown") => {
                                let details = &params["exceptionDetails"];
                                let message = details["exception"]["description"]
                                    .as_str()
                                    .or_else(|| details["text"].as_str())
                                    .unwrap_or("unknown JavaScript error");
                                let first = message.lines().next().unwrap_or(message);
                                state.errors.push(
                                    first.strip_prefix("Error: ").unwrap_or(first).to_owned(),
                                );
                                wake = true;
                            }
                            Some("Inspector.detached") => {
                                state.failure = Some("Chromium detached the page".to_owned());
                                wake = true;
                                stop = true;
                            }
                            _ => {}
                        }
                        drop(state);
                        if wake {
                            saved.notify();
                        }
                        if stop {
                            break;
                        }
                    }
                    Ok(_) => {}
                    Err(error) => {
                        saved.lock().failure =
                            Some(format!("Chromium event stream failed: {error}"));
                        saved.notify();
                        break;
                    }
                }
            }
        });
        let page = Page {
            context: context.to_owned(),
            session,
            shared,
            world: Mutex::new(None),
            ax_version: Mutex::new(None),
            listener,
        };
        for domain in [
            "Page.enable",
            "Runtime.enable",
            "Network.enable",
            "DOM.enable",
            "Accessibility.enable",
        ] {
            self.page_call(&page, domain, json!({}))?;
        }
        self.page_call(
            &page,
            "Runtime.addBinding",
            json!({"name":"__crucible_cdp_barrier","executionContextName":"crucible-cdp"}),
        )?;
        self.page_call(
            &page,
            "Emulation.setDeviceMetricsOverride",
            json!({"width": 1280, "height": 720, "deviceScaleFactor": 1, "mobile": false}),
        )?;
        Ok(page)
    }

    pub fn close_page(&self, page: &Page) -> Result<(), String> {
        self.call(
            None,
            "Target.disposeBrowserContext",
            json!({"browserContextId": page.context}),
        )
        .map(drop)
    }

    pub fn navigate(&self, page: &Page, url: &str) -> Result<(), String> {
        self.navigate_with(page, url, "load", 5_000)
    }

    pub fn navigate_with(
        &self,
        page: &Page,
        url: &str,
        wait_until: &str,
        timeout_ms: u64,
    ) -> Result<(), String> {
        if !matches!(
            wait_until,
            "commit" | "domcontentloaded" | "load" | "networkidle"
        ) {
            return Err(format!(
                "navigation waitUntil must be commit, domcontentloaded, load or networkidle, got {wait_until:?}"
            ));
        }
        let (before_loads, before_dom) = {
            let state = page.shared.lock();
            (state.loads, state.dom_loaded)
        };
        let result = self.page_call(page, "Page.navigate", json!({"url":url}))?;
        if let Some(error) = result.get("errorText").and_then(Value::as_str) {
            return Err(format!("navigation failed: {error}"));
        }
        if result.get("loaderId").is_none() {
            return Ok(());
        }
        *lock(&page.world) = None;
        page.set_ax_version(None);
        if wait_until == "commit" {
            return Ok(());
        }
        let started = Instant::now();
        let deadline = started + Duration::from_millis(timeout_ms);
        let mut state = page.shared.lock();
        let reached = |state: &Events| match wait_until {
            "domcontentloaded" => state.dom_loaded > before_dom,
            _ => state.loads > before_loads,
        };
        while !reached(&state) {
            if let Some(error) = &state.failure {
                return Err(error.clone());
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(format!(
                    "navigation to {url} did not finish in {timeout_ms} ms"
                ));
            }
            state = page.shared.wait(state, deadline - now);
        }
        drop(state);
        if wait_until == "networkidle" {
            let remaining = deadline.saturating_duration_since(Instant::now());
            self.idle(page, 0.5, remaining.as_secs_f64())?;
        }
        Ok(())
    }

    pub fn idle(&self, page: &Page, quiet: f64, timeout: f64) -> Result<(), String> {
        if !quiet.is_finite() || !timeout.is_finite() || quiet < 0.0 || timeout < 0.0 {
            return Err("network idle timeouts must be finite non-negative numbers".to_owned());
        }
        let start = Instant::now();
        let deadline = start + Duration::from_secs_f64(timeout);
        loop {
            self.synchronize(page)?;
            let mut state = page.shared.lock();
            if let Some(error) = &state.failure {
                return Err(error.clone());
            }
            let count = state.requests.len();
            let last_activity = state.last_request_activity.unwrap_or(start).max(start);
            let quiet_since = last_activity + Duration::from_secs_f64(quiet);
            let now = Instant::now();
            if count == 0 && now >= quiet_since {
                return Ok(());
            }
            if now >= deadline {
                return Err(format!(
                    "The page never went quiet: {count} request(s) still in flight after {timeout:.1}s."
                ));
            }
            let wake_at = if count == 0 {
                quiet_since.min(deadline)
            } else {
                (now + Duration::from_millis(50)).min(deadline)
            };
            state = page
                .shared
                .wait(state, wake_at.saturating_duration_since(now));
        }
    }

    pub fn errors(&self, page: &Page) -> Result<Vec<String>, String> {
        self.synchronize(page)?;
        let state = page.shared.lock();
        if let Some(error) = &state.failure {
            return Err(error.clone());
        }
        Ok(state.errors.clone())
    }

    pub fn call_page(&self, page: &Page, method: &str, params: &Value) -> Result<Value, String> {
        match method {
            "goto" => {
                let wait_until = params
                    .get("waitUntil")
                    .and_then(Value::as_str)
                    .unwrap_or("load");
                let timeout = timeout_ms(params)?;
                self.navigate_with(page, field(params, "url")?, wait_until, timeout)?;
                page.set_ax_version(None);
                Ok(json!({}))
            }
            "evaluateExpression" => {
                let result = self.evaluate(page, field(params, "expression")?)?;
                page.set_ax_version(None);
                Ok(json!({"value": encode_value(&result)}))
            }
            "evalOnSelectorAll" => {
                let selector_text = field(params, "selector")?;
                self.prepare_selector(page, selector_text)?;
                let selector =
                    serde_json::to_string(selector_text).map_err(|error| error.to_string())?;
                let value = self.evaluate(
                    page,
                    &format!(
                        "(() => {{ {SELECTOR_JS} return __crucibleSelect({selector}).length > 0; }})()"
                    ),
                )?;
                Ok(json!({"value":encode_value(&value)}))
            }
            "auditAccessibility" => crate::browser_a11y::audit(self, page, params),
            "accessibleName" => crate::browser_a11y::accessible_name(self, page, params),
            "accessibilityTree" => {
                let result = crate::browser_a11y::snapshot(self, page)?;
                Ok(json!({"tree": result["tree"]}))
            }
            "ariaSnapshot" => crate::browser_a11y::snapshot(self, page),
            "focusTrail" => crate::browser_a11y::focus_trail(self, page, params),
            "emulateMedia" => {
                let features = params.get("features").cloned().unwrap_or_else(|| json!([]));
                self.page_call(
                    page,
                    "Emulation.setEmulatedMedia",
                    json!({"features": features}),
                )?;
                Ok(json!({}))
            }
            "screenshot" => {
                let result =
                    self.page_call(page, "Page.captureScreenshot", json!({"format":"png"}))?;
                Ok(json!({"binary": field(&result, "data")?}))
            }
            "setViewportSize" => {
                let viewport = &params["viewportSize"];
                let width = viewport["width"]
                    .as_u64()
                    .ok_or("viewport width must be an integer")?;
                let height = viewport["height"]
                    .as_u64()
                    .ok_or("viewport height must be an integer")?;
                self.page_call(
                    page,
                    "Emulation.setDeviceMetricsOverride",
                    json!({"width":width,"height":height,"deviceScaleFactor":1,"mobile":false}),
                )?;
                Ok(json!({}))
            }
            "waitForSelector" => {
                let selector = field(params, "selector")?;
                let state = params
                    .get("state")
                    .and_then(Value::as_str)
                    .unwrap_or("visible");
                let timeout = timeout_ms(params)?;
                self.prepare_selector(page, selector)?;
                self.wait_selector(page, selector, state, timeout)?;
                Ok(json!({}))
            }
            "waitForFunction" => {
                let expression = field(params, "expression")?;
                let timeout = timeout_ms(params)?;
                self.wait_for_script(page, expression, timeout)?;
                Ok(json!({}))
            }
            "click" | "hover" | "fill" | "type" | "press" | "selectOption" => {
                let selector = field(params, "selector")?;
                let timeout = timeout_ms(params)?;
                self.prepare_selector(page, selector)?;
                let (x, y) =
                    self.position(page, selector, matches!(method, "click" | "hover"), timeout)?;
                match method {
                    "click" => self.click(page, x, y)?,
                    "hover" => self.mouse(page, "mouseMoved", x, y, "none", 0)?,
                    "fill" => self.fill(page, selector, field(params, "value")?)?,
                    "type" => {
                        self.focus(page, selector)?;
                        let delay = params["delay"].as_u64().unwrap_or(0);
                        self.type_text(page, field(params, "text")?, delay)?;
                    }
                    "press" => {
                        self.focus(page, selector)?;
                        self.press(page, field(params, "key")?)?;
                    }
                    "selectOption" => self.select(page, selector, params)?,
                    _ => unreachable!(),
                }
                page.set_ax_version(None);
                Ok(json!({}))
            }
            "keyboardPress" => {
                self.press(page, field(params, "key")?)?;
                page.set_ax_version(None);
                Ok(json!({}))
            }
            "dragAndDrop" => {
                let source = field(params, "source")?;
                let target = field(params, "target")?;
                let timeout = timeout_ms(params)?;
                self.prepare_selector(page, source)?;
                if target != source {
                    self.prepare_selector(page, target)?;
                }
                let (x, y) = self.position(page, source, true, timeout)?;
                self.mouse(page, "mouseMoved", x, y, "none", 0)?;
                self.mouse(page, "mousePressed", x, y, "left", 1)?;
                let (to_x, to_y) = match self.position(page, target, true, timeout) {
                    Ok(position) => position,
                    Err(error) => {
                        return match self.mouse(page, "mouseReleased", x, y, "left", 0) {
                            Ok(()) => Err(error),
                            Err(release) => {
                                Err(format!("{error}; releasing the mouse failed: {release}"))
                            }
                        };
                    }
                };
                let moved = self.mouse(page, "mouseMoved", to_x, to_y, "left", 1);
                let released = self.mouse(page, "mouseReleased", to_x, to_y, "left", 0);
                moved?;
                released?;
                page.set_ax_version(None);
                Ok(json!({}))
            }
            other => Err(format!(
                "native CDP browser does not yet support {other}; use backend = \"playwright\""
            )),
        }
    }

    fn prepare_selector(&self, page: &Page, selector: &str) -> Result<(), String> {
        if selector.contains("role=") {
            crate::browser_a11y::inject_ax(self, page)?;
        }
        Ok(())
    }

    fn synchronize(&self, page: &Page) -> Result<(), String> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let marker = format!(
            "crucible-cdp-barrier-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let expression = format!(
            "__crucible_cdp_barrier({})",
            serde_json::to_string(&marker).map_err(|error| error.to_string())?
        );
        let mut context = self.world_context(page)?;
        let result = match self.page_call(
            page,
            "Runtime.evaluate",
            json!({"expression":expression,"contextId":context}),
        ) {
            Ok(result) => result,
            Err(error)
                if error.contains("Cannot find context") || error.contains("Execution context") =>
            {
                *lock(&page.world) = None;
                context = self.world_context(page)?;
                self.page_call(
                    page,
                    "Runtime.evaluate",
                    json!({"expression":expression,"contextId":context}),
                )?
            }
            Err(error) => return Err(error),
        };
        if let Some(error) = result.get("exceptionDetails") {
            return Err(format!("Chromium event barrier failed: {error}"));
        }
        let deadline = Instant::now() + TIMEOUT;
        let mut state = page.shared.lock();
        loop {
            if let Some(error) = &state.failure {
                return Err(error.clone());
            }
            if state.markers.remove(&marker) {
                return Ok(());
            }
            let now = Instant::now();
            if now >= deadline {
                return Err("Chromium did not deliver the event barrier".to_owned());
            }
            state = page.shared.wait(state, deadline - now);
        }
    }

    fn world_context(&self, page: &Page) -> Result<i64, String> {
        if let Some(world) = lock(&page.world).as_ref() {
            return Ok(world.context);
        }
        let frame = self.page_call(page, "Page.getFrameTree", json!({}))?;
        let frame = frame
            .pointer("/frameTree/frame/id")
            .and_then(Value::as_str)
            .ok_or("Chromium returned no main frame")?
            .to_owned();
        let world = self.page_call(
            page,
            "Page.createIsolatedWorld",
            json!({"frameId":frame,"worldName":"crucible-cdp"}),
        )?;
        let context = world["executionContextId"]
            .as_i64()
            .ok_or("Chromium returned no isolated execution context")?;
        *lock(&page.world) = Some(World { context });
        Ok(context)
    }

    fn position(
        &self,
        page: &Page,
        selector: &str,
        receives_events: bool,
        timeout_ms: u64,
    ) -> Result<(f64, f64), String> {
        let encoded = serde_json::to_string(selector).map_err(|error| error.to_string())?;
        let expression = format!(
            "(() => {{ {SELECTOR_JS} const selector = {encoded}; const receives = {receives_events}; const timeout = {timeout_ms}; const started = performance.now(); return new Promise((resolve) => {{ const check = () => {{ let elements; try {{ elements = __crucibleSelect(selector); }} catch (error) {{ resolve({{error: String(error && error.message || error)}}); return; }} const el = elements[0]; if (el && !(receives && el.disabled)) {{ el.scrollIntoView({{block:'center', inline:'center'}}); const r = el.getBoundingClientRect(); const style = getComputedStyle(el); if (r.width > 0 && r.height > 0 && style.display !== 'none' && style.visibility !== 'hidden' && style.visibility !== 'collapse') {{ const x = r.x + r.width / 2, y = r.y + r.height / 2; const root = el.getRootNode && el.getRootNode(); const hit = (root && typeof root.elementFromPoint === 'function' ? root.elementFromPoint(x, y) : null) || document.elementFromPoint(x, y); if (!receives || (hit && (hit === el || el.contains(hit)))) {{ resolve({{x, y}}); return; }} }} }} if (performance.now() - started >= timeout) {{ resolve({{timeout:true}}); return; }} setTimeout(check, 16); }}; check(); }}); }})()"
        );
        let value = self.evaluate(page, &expression)?;
        if let Some(error) = value.get("error").and_then(Value::as_str) {
            return Err(format!("invalid selector {selector}: {error}"));
        }
        if let (Some(x), Some(y)) = (
            value.get("x").and_then(Value::as_f64),
            value.get("y").and_then(Value::as_f64),
        ) {
            return Ok((x, y));
        }
        Err(format!(
            "no visible element matches {selector} within {:.1} s",
            timeout_ms as f64 / 1000.0
        ))
    }

    fn wait_selector(
        &self,
        page: &Page,
        selector: &str,
        state: &str,
        timeout_ms: u64,
    ) -> Result<(), String> {
        if !matches!(state, "attached" | "detached" | "visible" | "hidden") {
            return Err(format!(
                "waitForSelector state must be attached, detached, visible or hidden, got {state:?}"
            ));
        }
        let encoded = serde_json::to_string(selector).map_err(|error| error.to_string())?;
        let state_js = serde_json::to_string(state).map_err(|error| error.to_string())?;
        let expression = format!(
            "(() => {{ {SELECTOR_JS} const selector = {encoded}; const state = {state_js}; const timeout = {timeout_ms}; const started = performance.now(); const visible = (el) => {{ if (!el || !(el instanceof Element) || el.hidden) return false; const style = getComputedStyle(el); if (style.display === 'none' || style.visibility === 'hidden' || style.visibility === 'collapse') return false; const r = el.getBoundingClientRect(); return r.width > 0 && r.height > 0; }}; return new Promise((resolve) => {{ const check = () => {{ let elements; try {{ elements = __crucibleSelect(selector); }} catch (error) {{ resolve({{error: String(error && error.message || error)}}); return; }} let ok = false; if (state === 'attached') ok = elements.length > 0; else if (state === 'detached') ok = elements.length === 0; else if (state === 'visible') ok = elements.some(visible); else ok = !elements.some(visible); if (ok) {{ resolve({{ok:true}}); return; }} if (performance.now() - started >= timeout) {{ resolve({{timeout:true}}); return; }} setTimeout(check, 16); }}; check(); }}); }})()"
        );
        let value = self.evaluate(page, &expression)?;
        if let Some(error) = value.get("error").and_then(Value::as_str) {
            return Err(format!("invalid selector {selector}: {error}"));
        }
        if value.get("ok").and_then(Value::as_bool) == Some(true) {
            return Ok(());
        }
        Err(format!(
            "no {state} element matches {selector} within {:.1} s",
            timeout_ms as f64 / 1000.0
        ))
    }

    pub(crate) fn wait_for_script(
        &self,
        page: &Page,
        expression: &str,
        timeout_ms: u64,
    ) -> Result<(), String> {
        let expression_js = format!(
            "(() => {{ const started = performance.now(); const timeout = {timeout_ms}; return new Promise((resolve) => {{ const check = () => {{ let ok = false; let error = null; try {{ ok = Boolean(({expression})); }} catch (caught) {{ error = String(caught && caught.message || caught); }} if (error !== null) {{ resolve({{error}}); return; }} if (ok) {{ resolve({{ok:true}}); return; }} if (performance.now() - started >= timeout) {{ resolve({{timeout:true}}); return; }} setTimeout(check, 16); }}; check(); }}); }})()"
        );
        let value = self.evaluate(page, &expression_js)?;
        if let Some(error) = value.get("error").and_then(Value::as_str) {
            return Err(format!("waitForFunction failed: {error}"));
        }
        if value.get("ok").and_then(Value::as_bool) == Some(true) {
            page.set_ax_version(None);
            return Ok(());
        }
        Err(format!(
            "condition did not hold within {:.1} s: {expression}",
            timeout_ms as f64 / 1000.0
        ))
    }

    fn mouse(
        &self,
        page: &Page,
        kind: &str,
        x: f64,
        y: f64,
        button: &str,
        buttons: u8,
    ) -> Result<(), String> {
        self.page_call(
            page,
            "Input.dispatchMouseEvent",
            json!({"type":kind,"x":x,"y":y,"button":button,"buttons":buttons,"clickCount":1}),
        )?;
        Ok(())
    }

    fn click(&self, page: &Page, x: f64, y: f64) -> Result<(), String> {
        self.mouse(page, "mouseMoved", x, y, "none", 0)?;
        self.mouse(page, "mousePressed", x, y, "left", 1)?;
        self.mouse(page, "mouseReleased", x, y, "left", 0)
    }

    fn fill(&self, page: &Page, selector: &str, value: &str) -> Result<(), String> {
        let selector = serde_json::to_string(selector).map_err(|error| error.to_string())?;
        let value = serde_json::to_string(value).map_err(|error| error.to_string())?;
        let result = self.evaluate(page, &format!("(() => {{ {SELECTOR_JS} const el = __crucibleSelect({selector})[0]; if (!el || el.disabled) return false; if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) {{ if (el.readOnly) return false; el.focus(); const proto = el instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype; const setter = Object.getOwnPropertyDescriptor(proto, 'value')?.set; if (!setter) return false; setter.call(el, {value}); el.dispatchEvent(new Event('input', {{bubbles:true}})); el.dispatchEvent(new Event('change', {{bubbles:true}})); return true; }} if (el.isContentEditable) {{ el.focus(); el.textContent = {value}; el.dispatchEvent(new InputEvent('input', {{bubbles:true, inputType:'insertText', data:{value}}})); el.dispatchEvent(new Event('change', {{bubbles:true}})); return true; }} return false; }})()"))?;
        if result == Value::Bool(true) {
            Ok(())
        } else {
            Err("cannot fill the selected field".to_owned())
        }
    }

    fn focus(&self, page: &Page, selector: &str) -> Result<(), String> {
        let selector = serde_json::to_string(selector).map_err(|error| error.to_string())?;
        let focused = self.evaluate(page, &format!("(() => {{ {SELECTOR_JS} const el = __crucibleSelect({selector})[0]; if (!el || el.disabled) return false; el.focus(); return document.activeElement === el; }})()"))?;
        if focused == Value::Bool(true) {
            Ok(())
        } else {
            Err("cannot focus the selected field".to_owned())
        }
    }

    fn select(&self, page: &Page, selector: &str, params: &Value) -> Result<(), String> {
        let selector = serde_json::to_string(selector).map_err(|error| error.to_string())?;
        let option = params
            .pointer("/options/0/valueOrLabel")
            .and_then(Value::as_str)
            .ok_or("no selected option")?;
        let option = serde_json::to_string(option).map_err(|error| error.to_string())?;
        let selected = self.evaluate(page, &format!("(() => {{ {SELECTOR_JS} const el = __crucibleSelect({selector})[0]; if (!(el instanceof HTMLSelectElement) || el.disabled) return false; const option = [...el.options].find(o => o.value === {option} || o.label === {option} || o.textContent.trim() === {option}); if (!option) return false; el.value = option.value; el.dispatchEvent(new Event('input', {{bubbles:true}})); el.dispatchEvent(new Event('change', {{bubbles:true}})); return true; }})()"))?;
        if selected == Value::Bool(true) {
            Ok(())
        } else {
            Err("no matching selectable option".to_owned())
        }
    }

    fn type_text(&self, page: &Page, text: &str, delay: u64) -> Result<(), String> {
        for character in text.chars() {
            let key = match character {
                '\n' => Some("Enter".to_owned()),
                '\r' => continue,
                '\t' => Some("Tab".to_owned()),
                other => Some(other.to_string()),
            };
            let Some(key) = key else {
                continue;
            };
            match parse_key(&key) {
                Ok(chord) => self.dispatch_chord(page, &chord)?,
                Err(_) => {
                    self.page_call(
                        page,
                        "Input.insertText",
                        json!({"text": character.to_string()}),
                    )?;
                }
            }
            if delay > 0 {
                thread::sleep(Duration::from_millis(delay));
            }
        }
        Ok(())
    }

    fn press(&self, page: &Page, key: &str) -> Result<(), String> {
        let chord = parse_key(key)?;
        self.dispatch_chord(page, &chord)
    }

    fn dispatch_chord(&self, page: &Page, chord: &KeyChord) -> Result<(), String> {
        if let Some(bit) = chord.modifier_only {
            self.dispatch_key(page, "keyDown", chord, bit, "")?;
            self.dispatch_key(page, "keyUp", chord, 0, "")?;
            return Ok(());
        }
        let mut active = 0u8;
        for modifier in MODIFIERS {
            if chord.modifiers & modifier.bit != 0 {
                active |= modifier.bit;
                let (key, code, vk) = modifier.key;
                self.dispatch_raw_key(
                    page,
                    RawKey {
                        kind: "keyDown",
                        key,
                        code,
                        vk,
                        modifiers: active,
                        text: "",
                    },
                )?;
            }
        }
        self.dispatch_key(page, "keyDown", chord, chord.modifiers, &chord.text)?;
        self.dispatch_key(page, "keyUp", chord, chord.modifiers, "")?;
        for modifier in MODIFIERS.iter().rev() {
            if active & modifier.bit != 0 {
                active &= !modifier.bit;
                let (key, code, vk) = modifier.key;
                self.dispatch_raw_key(
                    page,
                    RawKey {
                        kind: "keyUp",
                        key,
                        code,
                        vk,
                        modifiers: active,
                        text: "",
                    },
                )?;
            }
        }
        Ok(())
    }

    fn dispatch_key(
        &self,
        page: &Page,
        kind: &str,
        chord: &KeyChord,
        modifiers: u8,
        text: &str,
    ) -> Result<(), String> {
        self.dispatch_raw_key(
            page,
            RawKey {
                kind,
                key: &chord.key,
                code: &chord.code,
                vk: chord.vk,
                modifiers,
                text,
            },
        )
    }

    fn dispatch_raw_key(&self, page: &Page, key: RawKey<'_>) -> Result<(), String> {
        let mut params = json!({
            "type": key.kind,
            "key": key.key,
            "code": key.code,
            "windowsVirtualKeyCode": key.vk,
            "modifiers": key.modifiers,
        });
        if !key.text.is_empty() && key.kind == "keyDown" {
            params["text"] = json!(key.text);
        }
        self.page_call(page, "Input.dispatchKeyEvent", params)?;
        Ok(())
    }
}

struct RawKey<'a> {
    kind: &'a str,
    key: &'a str,
    code: &'a str,
    vk: u32,
    modifiers: u8,
    text: &'a str,
}

const ALT: u8 = 1;
const CONTROL: u8 = 2;
const META: u8 = 4;
const SHIFT: u8 = 8;

struct Modifier {
    bit: u8,
    key: (&'static str, &'static str, u32),
}

const MODIFIERS: [Modifier; 4] = [
    Modifier {
        bit: ALT,
        key: ("Alt", "AltLeft", 18),
    },
    Modifier {
        bit: CONTROL,
        key: ("Control", "ControlLeft", 17),
    },
    Modifier {
        bit: META,
        key: ("Meta", "MetaLeft", 91),
    },
    Modifier {
        bit: SHIFT,
        key: ("Shift", "ShiftLeft", 16),
    },
];

#[derive(Debug, Clone, PartialEq, Eq)]
struct KeyChord {
    key: String,
    code: String,
    vk: u32,
    text: String,
    modifiers: u8,
    modifier_only: Option<u8>,
}

struct BaseKey {
    key: String,
    shifted: String,
    code: String,
    vk: u32,
    text: String,
    shifted_text: String,
    needs_shift: bool,
}

impl BaseKey {
    fn named(key: &str, code: &str, vk: u32, text: &str) -> Self {
        Self {
            key: key.to_owned(),
            shifted: key.to_owned(),
            code: code.to_owned(),
            vk,
            text: text.to_owned(),
            shifted_text: text.to_owned(),
            needs_shift: false,
        }
    }

    fn physical(key: &str, shifted: &str, code: &str, vk: u32, needs_shift: bool) -> Self {
        Self {
            key: key.to_owned(),
            shifted: shifted.to_owned(),
            code: code.to_owned(),
            vk,
            text: key.to_owned(),
            shifted_text: shifted.to_owned(),
            needs_shift,
        }
    }
}

fn parse_key(input: &str) -> Result<KeyChord, String> {
    if input.is_empty() {
        return Err("native CDP key is empty".to_owned());
    }
    let (modifier_text, base) = if input == "+" {
        ("", "+")
    } else if let Some(prefix) = input.strip_suffix("++") {
        (prefix, "+")
    } else if let Some((modifiers, key)) = input.rsplit_once('+') {
        (modifiers, key)
    } else {
        ("", input)
    };
    if base.is_empty() {
        return Err(format!("native CDP key {input:?} names no key"));
    }
    let mut modifiers = 0u8;
    if !modifier_text.is_empty() {
        for modifier in modifier_text.split('+') {
            modifiers |= match modifier {
                "Alt" => ALT,
                "Control" | "Ctrl" => CONTROL,
                "Meta" => META,
                "Shift" => SHIFT,
                "ControlOrMeta" | "ControlOrCommand" => {
                    if cfg!(target_os = "macos") {
                        META
                    } else {
                        CONTROL
                    }
                }
                other => {
                    return Err(format!("native CDP does not support modifier {other:?}"));
                }
            };
        }
    }
    if let Some(bit) = modifier_bit(base) {
        let base =
            base_key(base).ok_or_else(|| format!("native CDP does not support key {base:?}"))?;
        return Ok(KeyChord {
            key: base.key,
            code: base.code,
            vk: base.vk,
            text: String::new(),
            modifiers: modifiers | bit,
            modifier_only: Some(bit),
        });
    }
    let base =
        base_key(base).ok_or_else(|| format!("native CDP does not yet support key {base:?}"))?;
    if base.needs_shift {
        modifiers |= SHIFT;
    }
    let shifted = modifiers & SHIFT != 0;
    let key = if shifted { base.shifted } else { base.key };
    let text = if shifted {
        base.shifted_text
    } else {
        base.text
    };
    let text = if modifiers & (ALT | CONTROL | META) == 0 {
        text
    } else {
        String::new()
    };
    Ok(KeyChord {
        key,
        code: base.code,
        vk: base.vk,
        text,
        modifiers,
        modifier_only: None,
    })
}

fn modifier_bit(name: &str) -> Option<u8> {
    match name {
        "Alt" => Some(ALT),
        "Control" | "Ctrl" => Some(CONTROL),
        "Meta" => Some(META),
        "Shift" => Some(SHIFT),
        _ => None,
    }
}

fn base_key(base: &str) -> Option<BaseKey> {
    if base == " " || base == "Space" {
        return Some(BaseKey::physical(" ", " ", "Space", 32, false));
    }
    if let Some(key) = named_key(base) {
        return Some(key);
    }
    if let Some(rest) = base.strip_prefix("Key")
        && rest.len() == 1
    {
        let byte = rest.as_bytes()[0];
        if byte.is_ascii_alphabetic() {
            let upper = (byte as char).to_ascii_uppercase();
            let lower = upper.to_ascii_lowercase();
            return Some(BaseKey::physical(
                &lower.to_string(),
                &upper.to_string(),
                &format!("Key{upper}"),
                u32::from(byte.to_ascii_uppercase()),
                false,
            ));
        }
    }
    if let Some(rest) = base.strip_prefix("Digit")
        && rest.len() == 1
        && rest.as_bytes()[0].is_ascii_digit()
    {
        let digit = rest.as_bytes()[0];
        let shifted = match digit {
            b'0' => ')',
            b'1' => '!',
            b'2' => '@',
            b'3' => '#',
            b'4' => '$',
            b'5' => '%',
            b'6' => '^',
            b'7' => '&',
            b'8' => '*',
            b'9' => '(',
            _ => unreachable!(),
        };
        let key = char::from(digit).to_string();
        return Some(BaseKey::physical(
            &key,
            &shifted.to_string(),
            &format!("Digit{}", char::from(digit)),
            u32::from(digit),
            false,
        ));
    }
    let chars: Vec<char> = base.chars().collect();
    if chars.len() != 1 {
        return None;
    }
    let character = chars[0];
    let upper = character.to_ascii_uppercase();
    if character.is_ascii_alphabetic() {
        let lower = character.to_ascii_lowercase();
        let needs_shift = character.is_ascii_uppercase();
        return Some(BaseKey::physical(
            &lower.to_string(),
            &upper.to_string(),
            &format!("Key{upper}"),
            u32::from(upper as u8),
            needs_shift,
        ));
    }
    let physical = [
        ('`', '~', "Backquote", 192u32),
        ('-', '_', "Minus", 189),
        ('=', '+', "Equal", 187),
        ('[', '{', "BracketLeft", 219),
        (']', '}', "BracketRight", 221),
        ('\\', '|', "Backslash", 220),
        (';', ':', "Semicolon", 186),
        ('\'', '"', "Quote", 222),
        (',', '<', "Comma", 188),
        ('.', '>', "Period", 190),
        ('/', '?', "Slash", 191),
        ('0', ')', "Digit0", 48),
        ('1', '!', "Digit1", 49),
        ('2', '@', "Digit2", 50),
        ('3', '#', "Digit3", 51),
        ('4', '$', "Digit4", 52),
        ('5', '%', "Digit5", 53),
        ('6', '^', "Digit6", 54),
        ('7', '&', "Digit7", 55),
        ('8', '*', "Digit8", 56),
        ('9', '(', "Digit9", 57),
    ];
    for (plain, shifted, code, vk) in physical {
        if character == plain {
            return Some(BaseKey::physical(
                &plain.to_string(),
                &shifted.to_string(),
                code,
                vk,
                false,
            ));
        }
        if character == shifted {
            return Some(BaseKey::physical(
                &plain.to_string(),
                &shifted.to_string(),
                code,
                vk,
                true,
            ));
        }
    }
    None
}

fn named_key(name: &str) -> Option<BaseKey> {
    if let Some(number) = name.strip_prefix('F')
        && let Ok(number) = number.parse::<u32>()
        && (1..=24).contains(&number)
    {
        return Some(BaseKey::named(name, name, 111 + number, ""));
    }
    if let Some(digit) = name.strip_prefix("Numpad")
        && digit.len() == 1
        && digit.as_bytes()[0].is_ascii_digit()
    {
        let byte = digit.as_bytes()[0];
        return Some(BaseKey::named(
            digit,
            name,
            96 + u32::from(byte - b'0'),
            digit,
        ));
    }
    let key = match name {
        "Enter" => BaseKey::named("Enter", "Enter", 13, "\r"),
        "NumpadEnter" => BaseKey::named("Enter", "NumpadEnter", 13, "\r"),
        "Tab" => BaseKey::named("Tab", "Tab", 9, ""),
        "Escape" | "Esc" => BaseKey::named("Escape", "Escape", 27, ""),
        "Backspace" => BaseKey::named("Backspace", "Backspace", 8, ""),
        "Delete" | "Del" => BaseKey::named("Delete", "Delete", 46, ""),
        "Insert" => BaseKey::named("Insert", "Insert", 45, ""),
        "Home" => BaseKey::named("Home", "Home", 36, ""),
        "End" => BaseKey::named("End", "End", 35, ""),
        "PageUp" => BaseKey::named("PageUp", "PageUp", 33, ""),
        "PageDown" => BaseKey::named("PageDown", "PageDown", 34, ""),
        "ArrowLeft" => BaseKey::named("ArrowLeft", "ArrowLeft", 37, ""),
        "ArrowUp" => BaseKey::named("ArrowUp", "ArrowUp", 38, ""),
        "ArrowRight" => BaseKey::named("ArrowRight", "ArrowRight", 39, ""),
        "ArrowDown" => BaseKey::named("ArrowDown", "ArrowDown", 40, ""),
        "Shift" => BaseKey::named("Shift", "ShiftLeft", 16, ""),
        "Control" | "Ctrl" => BaseKey::named("Control", "ControlLeft", 17, ""),
        "Alt" => BaseKey::named("Alt", "AltLeft", 18, ""),
        "Meta" => BaseKey::named("Meta", "MetaLeft", 91, ""),
        "CapsLock" => BaseKey::named("CapsLock", "CapsLock", 20, ""),
        "ContextMenu" => BaseKey::named("ContextMenu", "ContextMenu", 93, ""),
        "PrintScreen" => BaseKey::named("PrintScreen", "PrintScreen", 44, ""),
        "ScrollLock" => BaseKey::named("ScrollLock", "ScrollLock", 145, ""),
        "Pause" => BaseKey::named("Pause", "Pause", 19, ""),
        "NumLock" => BaseKey::named("NumLock", "NumLock", 144, ""),
        "NumpadMultiply" => BaseKey::named("*", "NumpadMultiply", 106, "*"),
        "NumpadAdd" | "Plus" => BaseKey::named("+", "NumpadAdd", 107, "+"),
        "NumpadSubtract" => BaseKey::named("-", "NumpadSubtract", 109, "-"),
        "NumpadDecimal" => BaseKey::named(".", "NumpadDecimal", 110, "."),
        "NumpadDivide" => BaseKey::named("/", "NumpadDivide", 111, "/"),
        "Backquote" => BaseKey::physical("`", "~", "Backquote", 192, false),
        "Minus" => BaseKey::physical("-", "_", "Minus", 189, false),
        "Equal" => BaseKey::physical("=", "+", "Equal", 187, false),
        "BracketLeft" => BaseKey::physical("[", "{", "BracketLeft", 219, false),
        "BracketRight" => BaseKey::physical("]", "}", "BracketRight", 221, false),
        "Backslash" => BaseKey::physical("\\", "|", "Backslash", 220, false),
        "Semicolon" => BaseKey::physical(";", ":", "Semicolon", 186, false),
        "Quote" => BaseKey::physical("'", "\"", "Quote", 222, false),
        "Comma" => BaseKey::physical(",", "<", "Comma", 188, false),
        "Period" => BaseKey::physical(".", ">", "Period", 190, false),
        "Slash" => BaseKey::physical("/", "?", "Slash", 191, false),
        _ => return None,
    };
    Some(key)
}

fn encode_value(value: &Value) -> Value {
    match value {
        Value::Null => json!({"v": "null"}),
        Value::Bool(value) => json!({"b": value}),
        Value::Number(value) => json!({"n": value}),
        Value::String(value) => json!({"s": value}),
        Value::Array(values) => json!({"a": values.iter().map(encode_value).collect::<Vec<_>>()}),
        Value::Object(values) => {
            json!({"o": values.iter().map(|(key, value)| json!({"k": key, "v": encode_value(value)})).collect::<Vec<_>>()})
        }
    }
}

impl Driver {
    pub(crate) fn evaluate(&self, page: &Page, expression: &str) -> Result<Value, String> {
        let result = self.page_call(
            page,
            "Runtime.evaluate",
            json!({"expression":expression,"returnByValue":true,"awaitPromise":true}),
        )?;
        if let Some(error) = result.get("exceptionDetails") {
            return Err(format!("JavaScript evaluation failed: {error}"));
        }
        Ok(result
            .pointer("/result/value")
            .cloned()
            .unwrap_or(Value::Null))
    }
}

fn field<'a>(value: &'a Value, key: &str) -> Result<&'a str, String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("Chromium returned no {key}"))
}

fn timeout_ms(params: &Value) -> Result<u64, String> {
    match params.get("timeout") {
        None | Some(Value::Null) => Ok(5_000),
        Some(value) => value.as_u64().ok_or_else(|| {
            "timeout must be a non-negative integer number of milliseconds".to_owned()
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_cover_letters_digits_punctuation_named_keys_and_modifiers() {
        let letter = parse_key("Alt+KeyF").unwrap();
        assert_eq!(letter.key, "f");
        assert_eq!(letter.code, "KeyF");
        assert_eq!(letter.vk, 70);
        assert_eq!(letter.modifiers, ALT);
        assert_eq!(letter.text, "");

        let shifted = parse_key("Shift+Digit1").unwrap();
        assert_eq!(shifted.key, "!");
        assert_eq!(shifted.text, "!");
        assert_eq!(shifted.modifiers, SHIFT);

        let punctuation = parse_key("?").unwrap();
        assert_eq!(punctuation.code, "Slash");
        assert_eq!(punctuation.modifiers, SHIFT);
        assert_eq!(punctuation.text, "?");

        let plus = parse_key("Control++").unwrap();
        assert_eq!(plus.key, "+");
        assert_eq!(plus.code, "Equal");
        assert_eq!(plus.modifiers, CONTROL | SHIFT);
        assert_eq!(plus.text, "");

        for (name, code, vk) in [
            ("Enter", "Enter", 13),
            ("Tab", "Tab", 9),
            ("Escape", "Escape", 27),
            ("Backspace", "Backspace", 8),
            ("Delete", "Delete", 46),
            ("Insert", "Insert", 45),
            ("Home", "Home", 36),
            ("End", "End", 35),
            ("PageUp", "PageUp", 33),
            ("PageDown", "PageDown", 34),
            ("ArrowLeft", "ArrowLeft", 37),
            ("ArrowUp", "ArrowUp", 38),
            ("ArrowRight", "ArrowRight", 39),
            ("ArrowDown", "ArrowDown", 40),
            ("F1", "F1", 112),
            ("F12", "F12", 123),
            ("Numpad5", "Numpad5", 101),
        ] {
            let key = parse_key(name).unwrap();
            assert_eq!(key.code, code, "{name}");
            assert_eq!(key.vk, vk, "{name}");
        }
        assert_eq!(parse_key("Space").unwrap().key, " ");
        assert!(parse_key("Shift+Nope").is_err());
        assert!(parse_key("Hyper+A").is_err());
    }
}
