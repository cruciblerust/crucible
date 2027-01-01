use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::Value;

use super::{Declared, run_config};

/// The value of `--flag VALUE` or `--flag=VALUE` in `args`.
fn arg_value(args: &[String], flag: &str) -> Option<String> {
    let prefix = format!("{flag}=");
    let mut at = 0;
    while at < args.len() {
        let arg = &args[at];
        if arg == flag {
            return args.get(at + 1).cloned();
        }
        if let Some(value) = arg.strip_prefix(&prefix) {
            return Some(value.to_owned());
        }
        at += 1;
    }
    None
}

pub(super) fn root_from_args(args: &[String]) -> PathBuf {
    arg_value(args, "--root")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_default())
}

/// The project's configured cache folder, for the offline subcommands.
pub(super) fn cache_directory(root: &Path, args: &[String]) -> PathBuf {
    let explicit = arg_value(args, "--config").map(PathBuf::from);
    let declared = if args.iter().any(|arg| arg == "--no-config") {
        Declared::default()
    } else {
        Declared::read_config(root, explicit.as_deref()).unwrap_or_default()
    };
    match declared.cache_directory.as_deref().unwrap_or(super::CACHE) {
        path if Path::new(path).is_absolute() => PathBuf::from(path),
        path => root.join(path),
    }
}

pub(super) fn tree_stamp(root: &Path, cache: Option<&Path>) -> Option<u64> {
    fn walk(root: &Path, dir: &Path, cache: Option<&Path>, hash: &mut u64) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let path = entry.path();
            if matches!(
                name.as_ref(),
                ".git" | ".crucible.cache" | "target" | "vendor" | "node_modules"
            ) || cache.is_some_and(|cache| cache == path)
            {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let stamp = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos() as u64);
            let relative = path.strip_prefix(root).unwrap_or(&path).to_string_lossy();
            for byte in relative.bytes().chain(stamp.to_le_bytes()) {
                *hash ^= u64::from(byte);
                *hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
            if meta.is_dir() {
                walk(root, &path, cache, hash);
            }
        }
    }
    if !root.is_dir() {
        return None;
    }
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    walk(root, root, cache, &mut hash);
    Some(hash)
}

fn has_js_tests(root: &Path) -> bool {
    fn walk(dir: &Path) -> bool {
        let Ok(entries) = fs::read_dir(dir) else {
            return false;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if matches!(
                name.as_str(),
                "node_modules" | "vendor" | "target" | ".git" | ".crucible.cache"
            ) {
                continue;
            }
            let path = entry.path();
            if path.is_dir() {
                if walk(&path) {
                    return true;
                }
            } else if crucible_js::is_test_file(&name) {
                return true;
            }
        }
        false
    }
    walk(root)
}

pub(super) fn print_config(args: &[String]) -> ExitCode {
    let root = root_from_args(args);
    let explicit = arg_value(args, "--config").map(PathBuf::from);
    let declared = if args.iter().any(|arg| arg == "--no-config") {
        Ok(Declared::default())
    } else {
        Declared::read_config(&root, explicit.as_deref())
    };
    match declared {
        Ok(declared) => {
            let document = run_config::document(&declared);
            match serde_json::to_string_pretty(&document) {
                Ok(text) => {
                    println!("{text}");
                    ExitCode::SUCCESS
                }
                Err(why) => {
                    eprintln!("crucible: config: {why}");
                    ExitCode::from(2)
                }
            }
        }
        Err(why) => {
            eprintln!("crucible: config: {why}");
            ExitCode::from(2)
        }
    }
}

pub(super) fn print_schema(args: &[String]) -> ExitCode {
    let mut kind = "config";
    let mut at = 2;
    while at < args.len() {
        match args[at].as_str() {
            "--root" | "--config" => at += 2,
            arg if arg.starts_with('-') => at += 1,
            arg => {
                kind = arg;
                at += 1;
            }
        }
    }
    let text = match kind {
        "config" => crucible_rules::schema::CONFIG_SCHEMA,
        "frontmatter" => crucible_rules::schema::FRONTMATTER_SCHEMA,
        other => {
            eprintln!("crucible: schema: unknown schema `{other}`; known: config, frontmatter");
            return ExitCode::from(2);
        }
    };
    print!("{text}");
    if !text.ends_with('\n') {
        println!();
    }
    ExitCode::SUCCESS
}

pub(super) fn migrate_config(args: &[String]) -> ExitCode {
    let root = root_from_args(args);
    let source = ["phpunit.xml", "phpunit.xml.dist"]
        .iter()
        .map(|name| root.join(name))
        .find(|path| path.is_file());
    let Some(source) = source else {
        eprintln!(
            "migrate-config: no phpunit.xml or phpunit.xml.dist under {}",
            root.display()
        );
        return ExitCode::from(2);
    };
    let Ok(xml) = fs::read_to_string(&source) else {
        return ExitCode::from(2);
    };
    let mut fields = serde_json::Map::new();
    let mut php = serde_json::Map::new();
    if let Some(at) = xml.find("bootstrap=\"") {
        let rest = &xml[at + "bootstrap=\"".len()..];
        if let Some(end) = rest.find('"') {
            php.insert("bootstrap".to_owned(), Value::from(&rest[..end]));
        }
    }
    let mut directories = Vec::new();
    let mut rest = xml.as_str();
    while let Some(at) = rest.find("<directory") {
        rest = &rest[at + "<directory".len()..];
        if let Some(start) = rest.find('>') {
            let after = &rest[start + 1..];
            if let Some(end) = after.find("</directory>") {
                let path = after[..end].trim();
                if !path.is_empty() && !directories.contains(&path.to_owned()) {
                    directories.push(path.to_owned());
                }
            }
        }
    }
    if !directories.is_empty() {
        fields.insert("tests".to_owned(), Value::from(directories));
    }
    if root.join("composer.json").is_file() {
        php.insert("declare".to_owned(), serde_json::json!(["phpunit"]));
    }
    let mut source_dirs = Vec::new();
    for folder in ["app", "src"] {
        if root.join(folder).is_dir() {
            source_dirs.push(folder);
        }
    }
    if !source_dirs.is_empty() {
        php.insert("source".to_owned(), serde_json::json!(source_dirs));
    }
    if !php.is_empty() {
        fields.insert("php".to_owned(), Value::Object(php));
    }
    let vc_test = root.join("scripts/vc-test/cli.mjs");
    let has_js_tests = has_js_tests(&root);
    let js_declared = if vc_test.is_file() {
        fields.insert(
            "js".to_owned(),
            serde_json::json!({
                "runner": "vc-test",
                "runners": {
                    "vc-test": {"script": "scripts/vc-test/cli.mjs"}
                }
            }),
        );
        true
    } else if [
        "vite.config.ts",
        "vite.config.js",
        "vite.config.mjs",
        "vitest.config.ts",
        "vitest.config.js",
    ]
    .iter()
    .any(|name| root.join(name).is_file())
        || has_js_tests
    {
        fields.insert("js".to_owned(), serde_json::json!({}));
        true
    } else {
        false
    };
    if has_js_tests && js_declared {
        fields.insert(
            "scan".to_owned(),
            serde_json::json!({"js": ["**/*.test.*", "**/*.spec.*"]}),
        );
    }
    let path = root.join("crucible.toml");
    if path.exists() {
        eprintln!("migrate-config: {} already exists", path.display());
        return ExitCode::from(2);
    }
    let body = match toml::to_string(&Value::Object(fields)) {
        Ok(body) => body,
        Err(why) => {
            eprintln!("migrate-config: {why}");
            return ExitCode::from(2);
        }
    };
    match fs::write(&path, body) {
        Ok(()) => {
            println!("migrate-config: wrote {}", path.display());
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("migrate-config: {why}");
            ExitCode::from(2)
        }
    }
}

pub(super) fn coverage_by_line(
    cache: &Path,
) -> Result<BTreeMap<String, BTreeMap<u64, BTreeSet<String>>>, String> {
    let path = cache.join("coverage-lines.json");
    let text = fs::read_to_string(&path)
        .map_err(|_| "no coverage-lines.json; run with --coverage first".to_owned())?;
    let value = serde_json::from_str::<Value>(&text)
        .map_err(|_| "coverage-lines.json is not JSON".to_owned())?;
    let mut by_file: BTreeMap<String, BTreeMap<u64, BTreeSet<String>>> = BTreeMap::new();
    for (id, files) in value
        .get("tests")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|m| m.iter())
    {
        for (file, lines) in files.as_object().into_iter().flat_map(|m| m.iter()) {
            for line in lines
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_u64)
            {
                by_file
                    .entry(file.clone())
                    .or_default()
                    .entry(line)
                    .or_default()
                    .insert(id.clone());
            }
        }
    }
    Ok(by_file)
}

pub(super) fn mutate(args: &[String]) -> ExitCode {
    struct Restore {
        path: PathBuf,
        text: String,
    }
    impl Drop for Restore {
        fn drop(&mut self) {
            let _ = fs::write(&self.path, &self.text);
        }
    }
    let root = root_from_args(args);
    let cache = cache_directory(&root, args);
    let mut target: Option<(String, u64)> = None;
    let mut require_detected = false;
    let mut json_path: Option<PathBuf> = None;
    let mut at = 2;
    while at < args.len() {
        let arg = &args[at];
        if arg == "--require-detected" {
            require_detected = true;
        } else if let Some(path) = arg.strip_prefix("--json=") {
            json_path = Some(PathBuf::from(path));
        } else if arg == "--json" {
            if let Some(path) = args.get(at + 1) {
                json_path = Some(PathBuf::from(path));
                at += 1;
            }
        } else if matches!(arg.as_str(), "--root" | "--format" | "--jobs") {
            at += 1;
        } else if arg == "mutate" || arg.starts_with("--") {
            // the subcommand and other flags
        } else if let Some((file, line)) = arg.rsplit_once(':')
            && let Ok(line) = line.parse::<u64>()
        {
            target = Some((file.replace('\\', "/"), line));
        }
        at += 1;
    }
    let by_file = match coverage_by_line(&cache) {
        Ok(by_file) => by_file,
        Err(why) => {
            eprintln!("mutate: {why}");
            return ExitCode::from(2);
        }
    };
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("cargo-crucible"));
    let mut killed = 0usize;
    let mut survived = 0usize;
    let mut restored = 0usize;
    let mut restored_ok = 0usize;
    let mut proved: Vec<Value> = Vec::new();
    let pairs = [("===", "!=="), ("!==", "==="), ("==", "!="), ("!=", "==")];
    for (file, lines) in by_file {
        if let Some((wanted, _)) = &target
            && wanted != &file
        {
            continue;
        }
        let path = root.join(&file);
        let Ok(original) = fs::read_to_string(&path) else {
            continue;
        };
        let source_lines: Vec<&str> = original.lines().collect();
        for (line, tests) in lines {
            if let Some((_, wanted)) = &target
                && *wanted != line
            {
                continue;
            }
            let Some(source) = source_lines.get((line as usize).saturating_sub(1)) else {
                continue;
            };
            let Some((from, to)) = pairs.iter().find(|(from, _)| source.contains(from)) else {
                continue;
            };
            let mut mutated = String::new();
            for (index, part) in original.split_inclusive('\n').enumerate() {
                if index as u64 + 1 == line {
                    mutated.push_str(&part.replacen(from, to, 1));
                } else {
                    mutated.push_str(part);
                }
            }
            let guard = Restore {
                path: path.clone(),
                text: original.clone(),
            };
            if fs::write(&path, &mutated).is_err() {
                continue;
            }
            let mut command = std::process::Command::new(&exe);
            command
                .arg("--root")
                .arg(&root)
                .arg("--jobs")
                .arg("1")
                .arg("--format")
                .arg("agent");
            for id in &tests {
                command.arg("--run-test-id").arg(id);
            }
            let output = command.output();
            let is_killed = match output {
                Ok(output) => !output.status.success(),
                Err(_) => false,
            };
            drop(guard);
            restored += 1;
            if fs::read_to_string(&path).is_ok_and(|text| text == original) {
                restored_ok += 1;
            }
            if is_killed {
                killed += 1;
                println!("MUTANT {file}:{line} {from} -> {to} killed");
                proved.push(serde_json::json!({"file": file, "line": line, "from": from, "to": to, "status": "killed"}));
            } else {
                survived += 1;
                println!("MUTANT {file}:{line} {from} -> {to} SURVIVED");
                proved.push(serde_json::json!({"file": file, "line": line, "from": from, "to": to, "status": "survived"}));
            }
        }
    }
    let total = killed + survived;
    let restoration = if restored == restored_ok {
        "verified"
    } else {
        "failed"
    };
    println!("mutations: {killed}/{total} killed; source restoration {restoration}");
    if let Some(path) = json_path {
        let report = serde_json::json!({
            "kind": "mutation-proof",
            "mutants": proved,
            "summary": {"total": total, "killed": killed, "survived": survived},
            "restoration": restoration,
            "successful": survived == 0 && restored == restored_ok,
        });
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Err(why) = fs::write(
            &path,
            serde_json::to_string_pretty(&report).unwrap_or_default(),
        ) {
            eprintln!("mutate: {}: {why}", path.display());
            return ExitCode::from(2);
        }
    }
    if total == 0 {
        eprintln!("mutate: no mutable lines with coverage were found");
        return ExitCode::from(2);
    }
    if require_detected && survived > 0 {
        eprintln!("mutate: detection requirement NOT SATISFIED ({survived} survived)");
        return ExitCode::from(1);
    }
    if survived == 0 && restored == restored_ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

pub(super) fn mutation_index(args: &[String]) -> ExitCode {
    let root = root_from_args(args);
    let cache = cache_directory(&root, args);
    let by_file = match coverage_by_line(&cache) {
        Ok(by_file) => by_file,
        Err(why) => {
            eprintln!("mutation-index: {why}");
            return ExitCode::from(2);
        }
    };
    let mut index: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (file, lines) in by_file {
        for (line, ids) in lines {
            index
                .entry(format!("{file}:{line}"))
                .or_default()
                .extend(ids);
        }
    }
    let out = Value::Object(
        index
            .into_iter()
            .map(|(key, tests)| {
                (
                    key,
                    Value::Array(tests.into_iter().map(Value::from).collect()),
                )
            })
            .collect(),
    );
    if let Some(at) = arg_value(args, "--out") {
        if let Err(why) = fs::write(&at, serde_json::to_string_pretty(&out).unwrap_or_default()) {
            eprintln!("mutation-index: {why}");
            return ExitCode::from(2);
        }
    } else {
        println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
    }
    ExitCode::SUCCESS
}
