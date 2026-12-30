//! Accessibility and ARIA support for the browser tier.
//!
//! The native CDP backend reads Chromium's own accessibility tree, so role
//! selectors and audits use the same accessible names and roles assistive
//! technology sees. The audit rules are shared with the Playwright backend,
//! which injects them into the page and falls back to the DOM ARIA resolver.

use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value, json};

use crate::browser_cdp::{Driver, Page, SELECTOR_JS};

const A11Y_JS: &str = include_str!("browser_a11y.js");

fn script(body: &str) -> String {
    format!("(() => {{ {SELECTOR_JS}\n{A11Y_JS}\n{body} }})()")
}

/// Fetches Chromium's accessibility tree and paints each DOM node's AX role,
/// name, and state into `globalThis.__crucibleAX`, so the in-page selector
/// engine uses Chrome's ARIA resolution instead of a JS approximation.
struct AxNode {
    role: String,
    name: String,
    description: String,
    ignored: bool,
    properties: Map<String, Value>,
}

fn ax_node(node: &Value) -> AxNode {
    let mut properties = Map::new();
    if let Some(list) = node.get("properties").and_then(Value::as_array) {
        for property in list {
            let Some(property_name) = property.get("name").and_then(Value::as_str) else {
                continue;
            };
            let Some(value) = property.pointer("/value/value") else {
                continue;
            };
            properties.insert(property_name.to_owned(), value.clone());
        }
    }
    AxNode {
        role: node
            .pointer("/role/value")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_ascii_lowercase(),
        name: node
            .pointer("/name/value")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        description: node
            .pointer("/description/value")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        ignored: node
            .get("ignored")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        properties,
    }
}

const AX_VERSION_JS: &str = r#"(() => {
  if (!globalThis.__crucibleAXObserver) {
    globalThis.__crucibleAXVersion = 0;
    const bump = () => { globalThis.__crucibleAXVersion = (globalThis.__crucibleAXVersion || 0) + 1; };
    const observer = new MutationObserver(bump);
    observer.observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
    globalThis.__crucibleAXObserver = observer;
  }
  const pending = globalThis.__crucibleAXObserver.takeRecords();
  if (pending.length > 0) {
    globalThis.__crucibleAXVersion = (globalThis.__crucibleAXVersion || 0) + 1;
  }
  return globalThis.__crucibleAXVersion || 0;
})()"#;

pub(crate) fn inject_ax(driver: &Driver, page: &Page) -> Result<(), String> {
    let version = driver.evaluate(page, AX_VERSION_JS)?.as_u64().unwrap_or(0);
    if page.ax_version() == Some(version) {
        return Ok(());
    }
    let result = driver.page_call(page, "Accessibility.getFullAXTree", json!({}))?;
    let nodes = result
        .get("nodes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut entries = Vec::new();
    for node in nodes {
        let Some(backend) = node.get("backendDOMNodeId").and_then(Value::as_u64) else {
            continue;
        };
        let ax = ax_node(&node);
        if ax.role.is_empty()
            || matches!(
                ax.role.as_str(),
                "statictext" | "inlinetextbox" | "linebreak" | "text"
            )
        {
            continue;
        }
        entries.push((backend, ax));
    }
    let resolve_calls = entries
        .iter()
        .map(|(backend, _)| {
            (
                "DOM.resolveNode".to_owned(),
                json!({"backendNodeId": backend, "objectGroup": "crucible-ax"}),
            )
        })
        .collect();
    let resolved = driver.call_many_on(page, resolve_calls);
    let mut paint = Vec::new();
    for ((_, ax), resolved) in entries.into_iter().zip(resolved) {
        let Ok(resolved) = resolved else {
            continue;
        };
        let Some(object_id) = resolved.pointer("/object/objectId").and_then(Value::as_str) else {
            continue;
        };
        paint.push((
            "Runtime.callFunctionOn".to_owned(),
            json!({
                "objectId": object_id,
                "functionDeclaration": "function(data) { const store = globalThis.__crucibleAX ||= new WeakMap(); if (this && (typeof this === 'object' || typeof this === 'function')) store.set(this, data); }",
                "arguments": [{"value": json!({
                    "role": ax.role,
                    "name": ax.name,
                    "description": ax.description,
                    "ignored": ax.ignored,
                    "properties": ax.properties,
                })}],
                "silent": true,
                "returnByValue": true,
            }),
        ));
    }
    let _ = driver.call_many_on(page, paint);
    let _ = driver.page_call(
        page,
        "Runtime.releaseObjectGroup",
        json!({"objectGroup": "crucible-ax"}),
    );
    page.set_ax_version(Some(version));
    Ok(())
}

pub(crate) fn audit(driver: &Driver, page: &Page, params: &Value) -> Result<Value, String> {
    inject_ax(driver, page)?;
    let options = params.get("options").cloned().unwrap_or_else(|| json!({}));
    let encoded = serde_json::to_string(&options).map_err(|error| error.to_string())?;
    let expression = script(&format!("return __crucibleAudit({encoded});"));
    driver.evaluate(page, &expression)
}

pub(crate) fn accessible_name(
    driver: &Driver,
    page: &Page,
    params: &Value,
) -> Result<Value, String> {
    inject_ax(driver, page)?;
    let selector = params
        .get("selector")
        .and_then(Value::as_str)
        .ok_or("no selector for accessibleName")?;
    let encoded = serde_json::to_string(selector).map_err(|error| error.to_string())?;
    let expression = script(&format!(
        "const element = __crucibleSelect({encoded})[0]; return element ? __crucibleSelect.a11y.normalize(__crucibleSelect.a11y.accessibleName(element, new Set(), true)) : '';"
    ));
    let name = driver.evaluate(page, &expression)?;
    Ok(json!({"name": name.as_str().unwrap_or_default()}))
}

pub(crate) fn snapshot(driver: &Driver, page: &Page) -> Result<Value, String> {
    let result = driver.page_call(page, "Accessibility.getFullAXTree", json!({}))?;
    let raw = result
        .get("nodes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut nodes: HashMap<String, Value> = HashMap::new();
    let mut children: HashSet<String> = HashSet::new();
    let mut order: Vec<String> = Vec::new();
    for node in &raw {
        let Some(id) = node.get("nodeId").and_then(Value::as_str) else {
            continue;
        };
        nodes.insert(id.to_owned(), node.clone());
        order.push(id.to_owned());
        if let Some(list) = node.get("childIds").and_then(Value::as_array) {
            for child in list {
                if let Some(child_id) = child.as_str() {
                    children.insert(child_id.to_owned());
                }
            }
        }
    }
    let mut roots: Vec<Value> = Vec::new();
    for id in &order {
        if children.contains(id) {
            continue;
        }
        let mut visiting = HashSet::new();
        roots.extend(expand_ax(id, &nodes, &mut visiting));
    }
    let tree = if roots.len() == 1 {
        roots.remove(0)
    } else {
        json!({
            "role": "rootwebarea",
            "name": "",
            "description": "",
            "properties": {},
            "children": roots,
        })
    };
    let mut lines = Vec::new();
    render_snapshot(&tree, 0, &mut lines);
    Ok(json!({"tree": tree, "snapshot": lines.join("\n")}))
}

fn expand_ax(
    id: &str,
    nodes: &HashMap<String, Value>,
    visiting: &mut HashSet<String>,
) -> Vec<Value> {
    if !visiting.insert(id.to_owned()) {
        return Vec::new();
    }
    let Some(node) = nodes.get(id) else {
        visiting.remove(id);
        return Vec::new();
    };
    let ax = ax_node(node);
    let mut children = Vec::new();
    if let Some(list) = node.get("childIds").and_then(Value::as_array) {
        for child in list {
            if let Some(child_id) = child.as_str() {
                children.extend(expand_ax(child_id, nodes, visiting));
            }
        }
    }
    visiting.remove(id);
    if ax.ignored || ax.role == "inlinetextbox" {
        return children;
    }
    if matches!(ax.role.as_str(), "generic" | "none" | "presentation") && ax.name.is_empty() {
        return children;
    }
    vec![json!({
        "role": ax.role,
        "name": ax.name,
        "description": ax.description,
        "properties": ax.properties,
        "children": children,
    })]
}

fn collapse(value: &str) -> String {
    value
        .replace(['\u{200b}', '\u{00ad}'], "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn state_tag(state: &str, value: &Value) -> Option<String> {
    let text = match value {
        Value::Bool(value) => value.to_string(),
        Value::String(value) => value.clone(),
        Value::Number(value) => value.to_string(),
        _ => return None,
    };
    let normalized = text.to_ascii_lowercase();
    match state {
        "checked" | "pressed" | "selected" | "expanded" => match normalized.as_str() {
            "true" => Some(format!("[{state}]")),
            "false" => Some(format!("[{state}=false]")),
            "mixed" => Some(format!("[{state}=mixed]")),
            _ => None,
        },
        "disabled" if normalized == "true" => Some("[disabled]".to_owned()),
        _ => None,
    }
}

fn render_snapshot(node: &Value, depth: usize, lines: &mut Vec<String>) {
    let role = node
        .get("role")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_ascii_lowercase();
    let children = node
        .get("children")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if role.is_empty() || role == "rootwebarea" || role == "webarea" {
        for child in &children {
            render_snapshot(child, depth, lines);
        }
        return;
    }
    if role == "text" || role == "statictext" {
        return;
    }
    let mut text_parts = Vec::new();
    let mut element_children = Vec::new();
    for child in &children {
        let child_role = child
            .get("role")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_ascii_lowercase();
        if child_role == "text" || child_role == "statictext" {
            if let Some(name) = child.get("name").and_then(Value::as_str) {
                let text = collapse(name);
                if !text.is_empty() {
                    text_parts.push(text);
                }
            }
        } else {
            element_children.push(child.clone());
        }
    }
    let own_name = node
        .get("name")
        .and_then(Value::as_str)
        .map(collapse)
        .unwrap_or_default();
    let display_name = if own_name.is_empty() {
        text_parts.join(" ")
    } else {
        own_name
    };
    let mut line = format!("{}- {role}", "  ".repeat(depth));
    if !display_name.is_empty() {
        line.push_str(&format!(
            " \"{}\"",
            display_name.replace('\\', "\\\\").replace('"', "\\\"")
        ));
    }
    if let Some(properties) = node.get("properties").and_then(Value::as_object) {
        for state in ["checked", "pressed", "selected", "expanded", "disabled"] {
            if let Some(value) = properties.get(state)
                && let Some(tag) = state_tag(state, value)
            {
                line.push(' ');
                line.push_str(&tag);
            }
        }
        if role == "heading"
            && let Some(level) = properties.get("level")
        {
            let level_text = match level {
                Value::Number(value) => value.to_string(),
                Value::String(value) => value.clone(),
                _ => String::new(),
            };
            if !level_text.is_empty() {
                line.push_str(&format!(" [level={level_text}]"));
            }
        }
    }
    if element_children.is_empty() {
        lines.push(line);
        return;
    }
    line.push(':');
    lines.push(line);
    for child in &element_children {
        render_snapshot(child, depth + 1, lines);
    }
}

/// Walks the page with real Tab key events, recording each stop and whether
/// its computed style changes between the unfocused baseline and focus.
pub(crate) fn focus_trail(driver: &Driver, page: &Page, params: &Value) -> Result<Value, String> {
    inject_ax(driver, page)?;
    let limit = params
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(100)
        .clamp(1, 500);
    let setup = format!(
        r#"(() => {{
          {SELECTOR_JS}
          const a11y = __crucibleSelect.a11y;
          const styleOf = (element) => {{
            const snapshot = (node) => {{
              if (!node) return '';
              const style = getComputedStyle(node);
              return [
                style.outlineStyle, style.outlineWidth, style.outlineColor, style.outlineOffset,
                style.boxShadow, style.border, style.backgroundColor, style.color,
                style.textDecorationLine, style.transform, style.filter,
              ].join('|');
            }};
            return snapshot(element) + '||' + snapshot(element.parentElement);
          }};
          const focusableSelector = 'a[href], area[href], button, input:not([type="hidden"]), select, textarea, iframe, summary, [tabindex], [contenteditable="true"], audio[controls], video[controls]';
          const rendered = (element) => {{
            if (!(element instanceof Element)) return false;
            const style = getComputedStyle(element);
            if (style.display === 'none' || style.visibility === 'hidden' || style.visibility === 'collapse') return false;
            return element.getClientRects().length > 0;
          }};
          const inert = (element) => !!(element.closest && element.closest('[inert]'));
          const focusable = [...document.querySelectorAll(focusableSelector)].filter((element) => {{
            if (element.disabled === true) return false;
            if (element.getAttribute('tabindex') === '-1') return false;
            if (inert(element)) return false;
            return rendered(element);
          }});
          if (document.activeElement && document.activeElement !== document.body && typeof document.activeElement.blur === 'function') {{
            document.activeElement.blur();
          }}
          const baseline = new WeakMap();
          for (const element of focusable) baseline.set(element, styleOf(element));
          const seen = new WeakSet();
          const selectorFor = (element) => {{
            if (element.id) return '#' + (typeof CSS !== 'undefined' && CSS.escape ? CSS.escape(element.id) : element.id);
            const test = element.getAttribute('data-test');
            if (test) return '[data-test="' + test.replace(/"/g, '\\"') + '"]';
            const parts = [];
            let current = element;
            while (current && current.nodeType === 1 && current !== document.documentElement && parts.length < 6) {{
              let index = 1;
              let sibling = current;
              while ((sibling = sibling.previousElementSibling)) {{
                if (sibling.tagName === current.tagName) index++;
              }}
              parts.unshift(current.tagName.toLowerCase() + ':nth-of-type(' + index + ')');
              if (current === document.body) break;
              current = current.parentElement;
            }}
            return parts.join(' > ');
          }};
          globalThis.__crucibleFocusRead = () => {{
            const element = document.activeElement;
            if (!element || element === document.body || element === document.documentElement) return null;
            const repeated = seen.has(element);
            seen.add(element);
            const before = baseline.get(element);
            const after = styleOf(element);
            const style = getComputedStyle(element);
            const indicator = (style.outlineStyle !== 'none' && Number.parseFloat(style.outlineWidth) > 0)
              || (style.boxShadow && style.boxShadow !== 'none');
            const visibleFocus = before === undefined ? indicator : before !== after;
            return {{
              selector: selectorFor(element),
              role: a11y.roleOf(element),
              name: a11y.normalize(a11y.accessibleName(element, new Set(), true)),
              visibleFocus,
              repeated,
            }};
          }};
          return focusable.length;
        }})()"#
    );
    let focusable = driver.evaluate(page, &setup)?;
    let mut trail = Vec::new();
    for _ in 0..limit {
        driver.page_call(
            page,
            "Input.dispatchKeyEvent",
            json!({"type":"keyDown","key":"Tab","code":"Tab","windowsVirtualKeyCode":9,"text":""}),
        )?;
        driver.page_call(
            page,
            "Input.dispatchKeyEvent",
            json!({"type":"keyUp","key":"Tab","code":"Tab","windowsVirtualKeyCode":9}),
        )?;
        let info = driver.evaluate(
            page,
            "globalThis.__crucibleFocusRead ? globalThis.__crucibleFocusRead() : null",
        )?;
        if info.is_null() {
            break;
        }
        if info
            .get("repeated")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            break;
        }
        trail.push(info);
    }
    Ok(json!({"trail": trail, "focusable": focusable}))
}

/// The Playwright backend runs the same selector, audit, and fallback
/// snapshot scripts through `evaluateExpression`.
pub(crate) fn fallback_expression(method: &str, params: &Value) -> Result<Option<String>, String> {
    let body = match method {
        "auditAccessibility" => {
            let options = params.get("options").cloned().unwrap_or_else(|| json!({}));
            let encoded = serde_json::to_string(&options).map_err(|error| error.to_string())?;
            format!("return __crucibleAudit({encoded});")
        }
        "ariaSnapshot" => "return {snapshot: __crucibleFallbackSnapshot()};".to_owned(),
        "accessibilityTree" => "return {tree: __crucibleFallbackTree()};".to_owned(),
        "accessibleName" => {
            let selector = params
                .get("selector")
                .and_then(Value::as_str)
                .ok_or("no selector for accessibleName")?;
            let encoded = serde_json::to_string(selector).map_err(|error| error.to_string())?;
            format!(
                "const element = __crucibleSelect({encoded})[0]; return {{name: element ? __crucibleSelect.a11y.normalize(__crucibleSelect.a11y.accessibleName(element, new Set(), true)) : ''}};"
            )
        }
        _ => return Ok(None),
    };
    Ok(Some(script(&body)))
}

/// Decodes Playwright's serialized protocol value (`s`, `n`, `b`, `v`, `a`,
/// `o`) into plain JSON for the browser methods Crucible answers itself.
pub(crate) fn decode_playwright_value(value: &Value) -> Value {
    if let Some(text) = value.get("s").and_then(Value::as_str) {
        return json!(text);
    }
    if let Some(number) = value.get("n") {
        return number.clone();
    }
    if let Some(boolean) = value.get("b") {
        return boolean.clone();
    }
    if value.get("v").is_some() {
        return Value::Null;
    }
    if let Some(items) = value.get("a").and_then(Value::as_array) {
        return Value::Array(items.iter().map(decode_playwright_value).collect());
    }
    if let Some(entries) = value.get("o").and_then(Value::as_array) {
        let mut map = Map::new();
        for entry in entries {
            if let (Some(key), Some(item)) =
                (entry.get("k").and_then(Value::as_str), entry.get("v"))
            {
                map.insert(key.to_owned(), decode_playwright_value(item));
            }
        }
        return Value::Object(map);
    }
    Value::Null
}
