//! `cargo-crucible mcp`: JSON-RPC tools over stdio.
use std::io::Write;
use std::process::{Command, Stdio};

mod common;

#[test]
fn mcp_serves_capabilities_listing_runs_and_last_failed() {
    let root = common::root("mcp", "serve", &["tests"]);
    std::fs::write(
        root.join("tests/A.crucible.md"),
        "# A\n\n```php\nit('passes', function (): void { expect(1)->toBe(1); });\n```\n",
    )
    .unwrap();
    let request = |id: u64, method: &str, params: serde_json::Value| {
        serde_json::json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
            .to_string()
    };
    let input = [
        request(
            1,
            "initialize",
            serde_json::json!({"protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}),
        ),
        serde_json::json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string(),
        request(2, "tools/list", serde_json::json!({})),
        request(3, "tools/call", serde_json::json!({"name": "crucible_list_tests", "arguments": {}})),
        request(4, "tools/call", serde_json::json!({"name": "crucible_run_tests", "arguments": {}})),
        request(5, "tools/call", serde_json::json!({"name": "crucible_config", "arguments": {}})),
        request(6, "tools/call", serde_json::json!({"name": "crucible_last_failed", "arguments": {}})),
        request(7, "tools/call", serde_json::json!({"name": "crucible_schema", "arguments": {"kind": "config"}})),
        request(8, "tools/call", serde_json::json!({"name": "crucible_schema", "arguments": {"kind": "frontmatter"}})),
    ]
    .join("\n")
        + "\n";
    let mut child = Command::new(env!("CARGO_BIN_EXE_cargo-crucible"))
        .arg("--root")
        .arg(&root)
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    let _ = std::fs::remove_dir_all(&root);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let responses: Vec<serde_json::Value> = stdout
        .lines()
        .map(|line| serde_json::from_str(line).unwrap_or_else(|e| panic!("{e}: {line}")))
        .collect();
    assert_eq!(
        8,
        responses.len(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        "cargo-crucible",
        responses[0]["result"]["serverInfo"]["name"]
    );
    let tools: Vec<&str> = responses[1]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|tool| tool["name"].as_str())
        .collect();
    assert!(tools.contains(&"crucible_list_tests"), "{tools:?}");
    assert!(tools.contains(&"crucible_run_tests"), "{tools:?}");
    assert!(tools.contains(&"crucible_config"), "{tools:?}");
    assert!(tools.contains(&"crucible_schema"), "{tools:?}");
    let listed = responses[2]["result"]["content"][0]["text"]
        .as_str()
        .unwrap();
    assert!(
        listed.contains("tests/A.crucible.md::it passes"),
        "{listed}"
    );
    let run = responses[3]["result"]["content"][0]["text"]
        .as_str()
        .unwrap();
    assert!(run.contains("\"outcome\": \"passed\""), "{run}");
    let config: serde_json::Value = serde_json::from_str(
        responses[4]["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(2, config["schema"]);
    assert_eq!(5000, config["js"]["testTimeout"]);
    let failed: serde_json::Value = serde_json::from_str(
        responses[5]["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(0, failed["tests"].as_array().unwrap().len());
    let config_schema = responses[6]["result"]["content"][0]["text"]
        .as_str()
        .unwrap();
    assert!(config_schema.contains("\"php\""), "{config_schema}");
    assert!(
        config_schema.contains("additionalProperties"),
        "{config_schema}"
    );
    let frontmatter_schema = responses[7]["result"]["content"][0]["text"]
        .as_str()
        .unwrap();
    assert!(
        frontmatter_schema.contains("\"crucible\""),
        "{frontmatter_schema}"
    );
    assert!(
        frontmatter_schema.contains("\"meta\""),
        "{frontmatter_schema}"
    );
}
