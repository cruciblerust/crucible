//! Chromium's DevTools transport for the PHP browser runner.

use std::collections::HashSet;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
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
    markers: HashSet<String>,
    failure: Option<String>,
}

pub struct Page {
    context: String,
    session: String,
    events: Arc<Mutex<Events>>,
    listener: tokio::task::JoinHandle<()>,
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
    _process: Process,
}

impl Drop for Driver {
    fn drop(&mut self) {
        let _ = self
            .client
            .send_raw_command_no_reply("Browser.close", json!({}));
    }
}

fn executable() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("CRUCIBLE_CHROME") {
        return Ok(path.into());
    }
    #[cfg(target_os = "macos")]
    {
        for path in [
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            "/Applications/Chromium.app/Contents/MacOS/Chromium",
        ] {
            if std::path::Path::new(path).is_file() {
                return Ok(path.into());
            }
        }
    }
    for path in std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()) {
        for name in ["google-chrome", "chromium", "chromium-browser"] {
            let candidate = path.join(name);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Err(
        "native browser needs Chrome or Chromium on PATH, or CRUCIBLE_CHROME set to its executable"
            .to_owned(),
    )
}

impl Driver {
    pub fn start() -> Result<Self, String> {
        let profile = tempfile::Builder::new()
            .prefix("crucible-chromium-")
            .tempdir()
            .map_err(|error| format!("could not create the browser profile: {error}"))?;
        let binary = executable()?;
        let mut command = Command::new(&binary);
        command
            .args(["--headless", "--remote-debugging-port=0", "--no-first-run"])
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
            _process: process,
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
        if let Some(failure) = &lock(&page.events).failure {
            return Err(failure.clone());
        }
        self.call(Some(&page.session), method, params)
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
        let events = Arc::new(Mutex::new(Events::default()));
        let mut receiver = self.client.subscribe();
        let saved = Arc::clone(&events);
        let watched = session.clone();
        let listener = self.runtime.spawn(async move {
            loop {
                match receiver.recv().await {
                    Ok(event) if event.session_id.as_deref() == Some(&watched) => {
                        let params = event.params.unwrap_or(Value::Null);
                        let mut state = lock(&saved);
                        match event.method.as_deref() {
                            Some("Network.requestWillBeSent") => {
                                if let Some(id) = params["requestId"].as_str() {
                                    state.requests.insert(id.to_owned());
                                    state.last_request_activity = Some(Instant::now());
                                }
                            }
                            Some("Network.loadingFinished" | "Network.loadingFailed") => {
                                if let Some(id) = params["requestId"].as_str()
                                    && state.requests.remove(id)
                                {
                                    state.last_request_activity = Some(Instant::now());
                                }
                            }
                            Some("Page.loadEventFired") => state.loads += 1,
                            Some("Runtime.bindingCalled") => {
                                if params["name"] == "__crucible_cdp_barrier"
                                    && let Some(marker) = params["payload"].as_str()
                                    && marker.starts_with("crucible-cdp-barrier-")
                                {
                                    state.markers.insert(marker.to_owned());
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
                            }
                            Some("Inspector.detached") => {
                                state.failure = Some("Chromium detached the page".to_owned());
                                break;
                            }
                            _ => {}
                        }
                    }
                    Ok(_) => {}
                    Err(error) => {
                        lock(&saved).failure =
                            Some(format!("Chromium event stream failed: {error}"));
                        break;
                    }
                }
            }
        });
        let page = Page {
            context: context.to_owned(),
            session,
            events,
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
        let before = lock(&page.events).loads;
        let result = self.page_call(page, "Page.navigate", json!({"url":url}))?;
        if let Some(error) = result.get("errorText").and_then(Value::as_str) {
            return Err(format!("navigation failed: {error}"));
        }
        if result.get("loaderId").is_none() {
            return Ok(());
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let state = lock(&page.events);
            if let Some(error) = &state.failure {
                return Err(error.clone());
            }
            if state.loads > before {
                return Ok(());
            }
            drop(state);
            if Instant::now() >= deadline {
                return Err(format!("navigation to {url} did not finish in 5 s"));
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    pub fn idle(&self, page: &Page, quiet: f64, timeout: f64) -> Result<(), String> {
        if !quiet.is_finite() || !timeout.is_finite() || quiet < 0.0 || timeout < 0.0 {
            return Err("network idle timeouts must be finite non-negative numbers".to_owned());
        }
        let start = Instant::now();
        loop {
            self.synchronize(page)?;
            let events = lock(&page.events);
            if let Some(error) = &events.failure {
                return Err(error.clone());
            }
            let count = events.requests.len();
            let last_activity = events.last_request_activity.unwrap_or(start).max(start);
            drop(events);
            if count == 0 && last_activity.elapsed().as_secs_f64() >= quiet {
                return Ok(());
            }
            if start.elapsed().as_secs_f64() >= timeout {
                return Err(format!(
                    "The page never went quiet: {count} request(s) still in flight after {timeout:.1}s."
                ));
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    pub fn errors(&self, page: &Page) -> Result<Vec<String>, String> {
        self.synchronize(page)?;
        let events = lock(&page.events);
        if let Some(error) = &events.failure {
            return Err(error.clone());
        }
        Ok(events.errors.clone())
    }

    pub fn call_page(&self, page: &Page, method: &str, params: &Value) -> Result<Value, String> {
        match method {
            "goto" => {
                self.navigate(page, field(params, "url")?)?;
                Ok(json!({}))
            }
            "evaluateExpression" => {
                let result = self.evaluate(page, field(params, "expression")?)?;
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
                self.prepare_selector(page, selector)?;
                self.position(page, selector, false)?;
                Ok(json!({}))
            }
            "click" | "hover" | "fill" | "type" | "press" | "selectOption" => {
                let selector = field(params, "selector")?;
                self.prepare_selector(page, selector)?;
                let (x, y) = self.position(page, selector, matches!(method, "click" | "hover"))?;
                match method {
                    "click" => self.click(page, x, y)?,
                    "hover" => self.mouse(page, "mouseMoved", x, y, "none", 0)?,
                    "fill" => self.fill(page, selector, field(params, "value")?)?,
                    "type" => {
                        self.focus(page, selector)?;
                        let delay = params["delay"].as_u64().unwrap_or(0);
                        for character in field(params, "text")?.chars() {
                            self.page_call(
                                page,
                                "Input.insertText",
                                json!({"text":character.to_string()}),
                            )?;
                            if delay > 0 {
                                thread::sleep(Duration::from_millis(delay));
                            }
                        }
                    }
                    "press" => {
                        self.focus(page, selector)?;
                        self.press(page, field(params, "key")?)?;
                    }
                    "selectOption" => self.select(page, selector, params)?,
                    _ => unreachable!(),
                }
                Ok(json!({}))
            }
            "dragAndDrop" => {
                let source = field(params, "source")?;
                let target = field(params, "target")?;
                self.prepare_selector(page, source)?;
                if target != source {
                    self.prepare_selector(page, target)?;
                }
                let (x, y) = self.position(page, source, true)?;
                self.mouse(page, "mouseMoved", x, y, "none", 0)?;
                self.mouse(page, "mousePressed", x, y, "left", 1)?;
                let (to_x, to_y) = match self.position(page, target, true) {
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
        let frame = self.page_call(page, "Page.getFrameTree", json!({}))?;
        let frame = frame
            .pointer("/frameTree/frame/id")
            .and_then(Value::as_str)
            .ok_or("Chromium returned no main frame")?;
        let world = self.page_call(
            page,
            "Page.createIsolatedWorld",
            json!({"frameId":frame,"worldName":"crucible-cdp"}),
        )?;
        let context = world["executionContextId"]
            .as_i64()
            .ok_or("Chromium returned no isolated execution context")?;
        let expression = format!(
            "__crucible_cdp_barrier({})",
            serde_json::to_string(&marker).map_err(|error| error.to_string())?
        );
        let result = self.page_call(
            page,
            "Runtime.evaluate",
            json!({"expression":expression,"contextId":context}),
        )?;
        if let Some(error) = result.get("exceptionDetails") {
            return Err(format!("Chromium event barrier failed: {error}"));
        }
        let started = Instant::now();
        loop {
            let mut events = lock(&page.events);
            if let Some(error) = &events.failure {
                return Err(error.clone());
            }
            if events.markers.remove(&marker) {
                return Ok(());
            }
            drop(events);
            if started.elapsed() > TIMEOUT {
                return Err("Chromium did not deliver the event barrier".to_owned());
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn position(
        &self,
        page: &Page,
        selector: &str,
        receives_events: bool,
    ) -> Result<(f64, f64), String> {
        let encoded = serde_json::to_string(selector).map_err(|error| error.to_string())?;
        let expression = format!(
            "(() => {{ {SELECTOR_JS} const el = __crucibleSelect({encoded})[0]; if (!el || ({receives_events} && el.disabled)) return null; el.scrollIntoView({{block:'center', inline:'center'}}); const r = el.getBoundingClientRect(); const style = getComputedStyle(el); if (!r.width || !r.height || style.visibility === 'hidden') return null; const x = r.x + r.width / 2, y = r.y + r.height / 2; const hit = document.elementFromPoint(x,y); if ({receives_events} && (!hit || (hit !== el && !el.contains(hit)))) return null; return [x,y]; }})()"
        );
        let started = Instant::now();
        loop {
            let value = self.evaluate(page, &expression)?;
            if let (Some(x), Some(y)) = (
                value.get(0).and_then(Value::as_f64),
                value.get(1).and_then(Value::as_f64),
            ) {
                return Ok((x, y));
            }
            if started.elapsed() >= Duration::from_secs(5) {
                return Err(format!("no visible element matches {selector} within 5 s"));
            }
            thread::sleep(Duration::from_millis(25));
        }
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
        let result = self.evaluate(page, &format!("(() => {{ {SELECTOR_JS} const el = __crucibleSelect({selector})[0]; if (!el || el.disabled || el.readOnly || !('value' in el)) return false; el.focus(); const proto = el instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype; const setter = Object.getOwnPropertyDescriptor(proto, 'value')?.set; if (!setter) return false; setter.call(el, {value}); el.dispatchEvent(new Event('input', {{bubbles:true}})); el.dispatchEvent(new Event('change', {{bubbles:true}})); return true; }})()"))?;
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
        let selected = self.evaluate(page, &format!("(() => {{ {SELECTOR_JS} const el = __crucibleSelect({selector})[0]; if (!(el instanceof HTMLSelectElement) || el.disabled) return false; const option = [...el.options].find(o => o.value === {option} || o.label === {option}); if (!option) return false; el.value = option.value; el.dispatchEvent(new Event('input', {{bubbles:true}})); el.dispatchEvent(new Event('change', {{bubbles:true}})); return true; }})()"))?;
        if selected == Value::Bool(true) {
            Ok(())
        } else {
            Err("no matching selectable option".to_owned())
        }
    }

    fn press(&self, page: &Page, key: &str) -> Result<(), String> {
        let parts: Vec<_> = key.split('+').collect();
        let key = parts.last().copied().unwrap_or_default();
        let mut modifiers = 0u8;
        for modifier in &parts[..parts.len().saturating_sub(1)] {
            modifiers |= match *modifier {
                "Alt" => 1,
                "Control" => 2,
                "Meta" => 4,
                "Shift" => 8,
                other => return Err(format!("native CDP does not support modifier {other:?}")),
            };
        }
        let letter = key
            .strip_prefix("Key")
            .filter(|letter| letter.len() == 1 && letter.as_bytes()[0].is_ascii_uppercase());
        let character = if key.len() == 1 && key.as_bytes()[0].is_ascii_alphanumeric() {
            Some(key)
        } else {
            letter
        };
        if let Some(character) = character {
            let byte = character.as_bytes()[0];
            let code = if byte.is_ascii_alphabetic() {
                format!("Key{}", (byte as char).to_ascii_uppercase())
            } else {
                format!("Digit{}", byte as char)
            };
            let rendered = if modifiers & 8 != 0 {
                character.to_ascii_uppercase()
            } else {
                character.to_ascii_lowercase()
            };
            let text = if modifiers & 7 == 0 {
                rendered.as_str()
            } else {
                ""
            };
            let virtual_key = byte.to_ascii_uppercase();
            self.page_call(page, "Input.dispatchKeyEvent", json!({"type":"keyDown","key":rendered,"code":code,"windowsVirtualKeyCode":virtual_key,"modifiers":modifiers,"text":text}))?;
            self.page_call(page, "Input.dispatchKeyEvent", json!({"type":"keyUp","key":rendered,"code":code,"windowsVirtualKeyCode":virtual_key,"modifiers":modifiers}))?;
            return Ok(());
        }
        let (key, code, virtual_key, text) = match key {
            "Enter" => ("Enter", "Enter", 13, "\r"),
            "Tab" => ("Tab", "Tab", 9, ""),
            "Escape" => ("Escape", "Escape", 27, ""),
            "Backspace" => ("Backspace", "Backspace", 8, ""),
            "Delete" => ("Delete", "Delete", 46, ""),
            "ArrowLeft" => ("ArrowLeft", "ArrowLeft", 37, ""),
            "ArrowUp" => ("ArrowUp", "ArrowUp", 38, ""),
            "ArrowRight" => ("ArrowRight", "ArrowRight", 39, ""),
            "ArrowDown" => ("ArrowDown", "ArrowDown", 40, ""),
            other => {
                return Err(format!(
                    "native CDP does not yet support key {other:?}; use backend = \"playwright\""
                ));
            }
        };
        self.page_call(page, "Input.dispatchKeyEvent", json!({"type":"keyDown","key":key,"code":code,"windowsVirtualKeyCode":virtual_key,"modifiers":modifiers,"text":text}))?;
        self.page_call(
            page,
            "Input.dispatchKeyEvent",
            json!({"type":"keyUp","key":key,"code":code,"windowsVirtualKeyCode":virtual_key,"modifiers":modifiers}),
        )?;
        Ok(())
    }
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
