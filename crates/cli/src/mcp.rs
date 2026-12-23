//! `cargo-crucible mcp`: a Model Context Protocol server over stdio
//! (newline-delimited JSON-RPC 2.0) exposing Crucible to coding agents:
//! capabilities, the normalized config, test listing, a test run, and the last
//! failed tests.

use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

/// Serves JSON-RPC on stdin/stdout until EOF; returns the process exit code.
pub fn serve(root: PathBuf) -> u8 {
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let request: Value = match serde_json::from_str(line) {
            Ok(value) => value,
            Err(error) => {
                let response = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": {"code": -32700, "message": format!("parse error: {error}")}
                });
                if writeln!(stdout, "{response}").is_err() {
                    break;
                }
                let _ = stdout.flush();
                continue;
            }
        };
        if let Some(response) = handle(&request, &root) {
            if writeln!(stdout, "{response}").is_err() {
                break;
            }
            let _ = stdout.flush();
        }
    }
    0
}

fn handle(request: &Value, root: &Path) -> Option<Value> {
    let id = request.get("id").cloned();
    let method = request
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or_default();
    // Notifications have no id and no response.
    let id = id?;
    let result = match method {
        "initialize" => Ok(json!({
            "protocolVersion": request
                .pointer("/params/protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or("2024-11-05"),
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "cargo-crucible", "version": env!("CARGO_PKG_VERSION")},
            "instructions": "Use crucible_list_tests before crucible_run_tests; paths, filters, tags, refs and groups narrow the run. Use last_failed to rerun recent failures."
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": tools()})),
        "tools/call" => call(request.get("params").unwrap_or(&Value::Null), root),
        other => Err((-32601, format!("method not found: {other}"))),
    };
    Some(match result {
        Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
        Err((code, message)) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {"code": code, "message": message}
        }),
    })
}

fn tools() -> Vec<Value> {
    vec![
        json!({
            "name": "crucible_capabilities",
            "description": "Return Crucible's machine-readable capability document.",
            "inputSchema": {"type": "object", "properties": {}}
        }),
        json!({
            "name": "crucible_list_tests",
            "description": "List the selected tests as JSON (id, file, name, anchor, line, groups, tags, refs).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "only": {"type": "array", "items": {"type": "string"}, "description": "Sides: php, js"},
                    "tag": {"type": "array", "items": {"type": "string"}},
                    "exclude_tag": {"type": "array", "items": {"type": "string"}},
                    "ref": {"type": "array", "items": {"type": "string"}, "description": "KEY=VALUE pairs"},
                    "group": {"type": "array", "items": {"type": "string"}},
                    "exclude_group": {"type": "array", "items": {"type": "string"}},
                    "filter": {"type": "string"},
                    "paths": {"type": "array", "items": {"type": "string"}},
                    "changed": {"type": "string"},
                    "related": {"type": "array", "items": {"type": "string"}}
                }
            }
        }),
        json!({
            "name": "crucible_run_tests",
            "description": "Run the selected tests and return the JSON report. Set last_failed to rerun tests that failed most recently.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "last_failed": {"type": "boolean", "description": "Rerun the tests whose most recent recorded outcome failed."},
                    "only": {"type": "array", "items": {"type": "string"}},
                    "tag": {"type": "array", "items": {"type": "string"}},
                    "exclude_tag": {"type": "array", "items": {"type": "string"}},
                    "ref": {"type": "array", "items": {"type": "string"}},
                    "exclude_ref": {"type": "array", "items": {"type": "string"}},
                    "group": {"type": "array", "items": {"type": "string"}},
                    "exclude_group": {"type": "array", "items": {"type": "string"}},
                    "filter": {"type": "string"},
                    "paths": {"type": "array", "items": {"type": "string"}},
                    "changed": {"type": "string"},
                    "related": {"type": "array", "items": {"type": "string"}},
                    "jobs": {"type": "integer", "minimum": 1},
                    "no_cache": {"type": "boolean"},
                    "lock_timeout": {"type": "number", "minimum": 0},
                    "fail_on_skipped": {"type": "boolean"},
                    "fail_on_flaky": {"type": "boolean"},
                    "fail_on_all_issues": {"type": "boolean"},
                    "no_fail_on_empty_test_suite": {"type": "boolean"},
                    "profile": {"type": "boolean"},
                    "repeat": {"type": "integer", "minimum": 1},
                    "retries": {"type": "integer", "minimum": 0},
                    "stop_on_failure": {"type": "boolean"},
                    "shard": {"type": "string", "pattern": "^[1-9][0-9]*/[1-9][0-9]*$", "description": "Run only this test shard, M/N."}
                }
            }
        }),
        json!({
            "name": "crucible_run_last_failed",
            "description": "Rerun tests whose most recent recorded outcome was fail, error, or risky.",
            "inputSchema": {"type": "object", "properties": {}}
        }),
        json!({
            "name": "crucible_config",
            "description": "Return the normalized project configuration JSON (schema, defaults, fingerprint).",
            "inputSchema": {"type": "object", "properties": {}}
        }),
        json!({
            "name": "crucible_schema",
            "description": "Return the JSON Schema that binds crucible.toml or Markdown frontmatter.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "kind": {"type": "string", "enum": ["config", "frontmatter"], "description": "Which schema; default config."}
                }
            }
        }),
        json!({
            "name": "crucible_last_failed",
            "description": "List the tests whose most recent recorded outcome was fail, error, or risky.",
            "inputSchema": {"type": "object", "properties": {}}
        }),
    ]
}

fn call(params: &Value, root: &Path) -> Result<Value, (i64, String)> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let arguments = params.get("arguments").unwrap_or(&Value::Null);
    let result = match name {
        "crucible_capabilities" => run_self(root, &["--capabilities".to_owned()]),
        "crucible_list_tests" => {
            let mut args = selection_args(arguments, false);
            args.push("--list-tests-json".to_owned());
            run_self(root, &args)
        }
        "crucible_run_tests" => {
            let mut args = selection_args(arguments, true);
            args.push("--format".to_owned());
            args.push("json".to_owned());
            run_self(root, &args)
        }
        "crucible_run_last_failed" => run_self(
            root,
            &[
                "--last-failed".to_owned(),
                "--format".to_owned(),
                "json".to_owned(),
            ],
        ),
        "crucible_config" => run_config(root),
        "crucible_schema" => match arguments
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("config")
        {
            "config" => (
                0,
                crucible_rules::schema::CONFIG_SCHEMA.to_owned(),
                String::new(),
            ),
            "frontmatter" => (
                0,
                crucible_rules::schema::FRONTMATTER_SCHEMA.to_owned(),
                String::new(),
            ),
            other => return Err((-32602, format!("unknown schema kind: {other}"))),
        },
        "crucible_last_failed" => last_failed(root),
        other => return Err((-32602, format!("unknown tool: {other}"))),
    };
    let (code, stdout, stderr) = result;
    let text = if !stdout.trim().is_empty() && code < 2 {
        stdout
    } else if !stdout.trim().is_empty() {
        format!("{stdout}\n{stderr}")
    } else {
        stderr.clone()
    };
    let mut content = vec![json!({"type": "text", "text": text})];
    if name == "crucible_run_tests"
        && arguments.get("profile").and_then(Value::as_bool) == Some(true)
        && code < 2
        && !stderr.trim().is_empty()
    {
        content.push(json!({"type": "text", "text": stderr}));
    }
    Ok(json!({"content": content, "isError": code >= 2}))
}

fn selection_args(arguments: &Value, allow_excludes: bool) -> Vec<String> {
    let mut args = Vec::new();
    if allow_excludes && arguments.get("last_failed").and_then(Value::as_bool) == Some(true) {
        args.push("--last-failed".to_owned());
    }
    let list = |key: &str| -> Vec<String> {
        arguments
            .get(key)
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default()
    };
    let push_values = |args: &mut Vec<String>, flag: &str, key: &str| {
        for value in list(key) {
            args.push(flag.to_owned());
            args.push(value);
        }
    };
    push_values(&mut args, "--only", "only");
    push_values(&mut args, "--tag", "tag");
    push_values(&mut args, "--ref", "ref");
    push_values(&mut args, "--group", "group");
    if allow_excludes {
        push_values(&mut args, "--exclude-tag", "exclude_tag");
        push_values(&mut args, "--exclude-ref", "exclude_ref");
        push_values(&mut args, "--exclude-group", "exclude_group");
    }
    if let Some(filter) = arguments.get("filter").and_then(Value::as_str) {
        args.push("--filter".to_owned());
        args.push(filter.to_owned());
    }
    if let Some(changed) = arguments.get("changed").and_then(Value::as_str) {
        args.push(format!("--changed={changed}"));
    }
    push_values(&mut args, "--related", "related");
    if allow_excludes {
        if arguments.get("no_cache").and_then(Value::as_bool) == Some(true) {
            args.push("--no-cache".to_owned());
        }
        if let Some(jobs) = arguments.get("jobs").and_then(Value::as_u64) {
            args.push("--jobs".to_owned());
            args.push(jobs.to_string());
        }
        if let Some(seconds) = arguments.get("lock_timeout").and_then(Value::as_f64) {
            args.push("--lock-timeout".to_owned());
            args.push(seconds.to_string());
        }
        for (key, flag) in [
            ("fail_on_skipped", "--fail-on-skipped"),
            ("fail_on_flaky", "--fail-on-flaky"),
            ("fail_on_all_issues", "--fail-on-all-issues"),
            (
                "no_fail_on_empty_test_suite",
                "--no-fail-on-empty-test-suite",
            ),
            ("profile", "--profile"),
        ] {
            if arguments.get(key).and_then(Value::as_bool) == Some(true) {
                args.push(flag.to_owned());
            }
        }
        for (key, flag) in [("repeat", "--repeat"), ("retries", "--retries")] {
            if let Some(value) = arguments.get(key).and_then(Value::as_u64) {
                args.push(flag.to_owned());
                args.push(value.to_string());
            }
            if arguments.get("stop_on_failure").and_then(Value::as_bool) == Some(true) {
                args.push("--stop-on-failure".to_owned());
            }
            if let Some(shard) = arguments.get("shard").and_then(Value::as_str) {
                args.push("--shard".to_owned());
                args.push(shard.to_owned());
            }
        }
    }
    args.extend(list("paths"));
    args
}

fn run_config(root: &Path) -> (i32, String, String) {
    let mut command = Command::new(binary());
    command.arg("config").arg("--root").arg(root);
    captured(&mut command)
}

fn run_self(root: &Path, args: &[String]) -> (i32, String, String) {
    let mut command = Command::new(binary());
    command.arg("--root").arg(root).args(args);
    captured(&mut command)
}

fn binary() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("cargo-crucible"))
}

fn captured(command: &mut Command) -> (i32, String, String) {
    match command.output() {
        Ok(output) => (
            output.status.code().unwrap_or(2),
            String::from_utf8_lossy(&output.stdout).into_owned(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        ),
        Err(error) => (2, String::new(), format!("could not start: {error}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_arguments_forward_last_failed_and_run_policies() {
        let args = selection_args(
            &json!({
                "last_failed": true,
                "fail_on_skipped": true,
                "fail_on_flaky": true,
                "fail_on_all_issues": true,
                "no_fail_on_empty_test_suite": true,
                "profile": true,
                "repeat": 3,
                "retries": 2,
                "stop_on_failure": true,
                "shard": "1/2"
            }),
            true,
        );
        for flag in [
            "--last-failed",
            "--fail-on-skipped",
            "--fail-on-flaky",
            "--fail-on-all-issues",
            "--no-fail-on-empty-test-suite",
            "--profile",
        ] {
            assert!(args.iter().any(|arg| arg == flag), "{flag}: {args:?}");
        }
        assert!(args.windows(2).any(|pair| pair == ["--repeat", "3"]));
        assert!(args.windows(2).any(|pair| pair == ["--retries", "2"]));
        assert!(args.iter().any(|arg| arg == "--stop-on-failure"));
        assert!(args.windows(2).any(|pair| pair == ["--shard", "1/2"]));
    }
}

fn last_failed(root: &Path) -> (i32, String, String) {
    let path = root.join(".crucible.cache/results.json");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return (
            0,
            "{\"version\":1,\"tests\":[]}\n".to_owned(),
            String::new(),
        );
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return (2, String::new(), format!("{} is not JSON", path.display()));
    };
    let tests: Vec<Value> = value["tests"]
        .as_object()
        .map(|tests| {
            tests
                .iter()
                .filter(|(_, entry)| {
                    matches!(
                        entry["outcomes"][0].as_str(),
                        Some("fail" | "error" | "risky")
                    )
                })
                .map(|(id, _)| json!({"id": id}))
                .collect()
        })
        .unwrap_or_default();
    (
        0,
        serde_json::to_string_pretty(&json!({"version": 1, "tests": tests})).unwrap_or_default()
            + "\n",
        String::new(),
    )
}
