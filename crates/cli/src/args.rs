use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use super::{ListKind, Options, USAGE};
use crate::{order, paths, plugins, readers, run_report};

pub(super) fn parse(mut args: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut options = Options {
        root: std::env::current_dir().map_err(|e| e.to_string())?,
        php: "php".to_owned(),
        jobs: thread::available_parallelism().map_or(1, usize::from),
        events: None,
        filter: None,
        exclude_filter: Vec::new(),
        changed: None,
        related: Vec::new(),
        last_failed: false,
        coverage: false,
        observe: false,
        shard: None,
        repeat: 1,
        retries: 0,
        stop_on_failure: false,
        fail_on_skipped: false,
        fail_on_flaky: false,
        fail_on_all_issues: false,
        no_fail_on_empty: false,
        profile: false,
        update_snapshots: false,
        phpstan_init: false,
        watch: false,
        coverage_min: None,
        coverage_outputs: BTreeMap::new(),
        test_files_file: None,
        run_ids: Vec::new(),
        readers: readers::Asked::default(),
        report: run_report::Asked::default(),
        order: order::Asked::default(),
        plugins: plugins::Asked::default(),
        paths: Vec::new(),
        config: None,
        no_config: false,
        only: Vec::new(),
        no_gate: false,
        tags: Vec::new(),
        exclude_tags: Vec::new(),
        refs: Vec::new(),
        exclude_refs: Vec::new(),
        groups: Vec::new(),
        exclude_groups: Vec::new(),
        capabilities: false,
        list: None,
        line: None,
        no_cache: false,
        lock_timeout: Duration::from_secs(300),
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
            "--exclude-filter" => {
                let pattern = value("--exclude-filter")?;
                if pattern.is_empty() {
                    return Err(format!(
                        "--exclude-filter takes a pattern, and this one is empty\n{USAGE}"
                    ));
                }
                options.exclude_filter.push(pattern);
            }
            "--dirty" => options.changed = Some("HEAD".to_owned()),
            "--shard" => {
                let spec = value("--shard")?;
                let (part, of) = spec
                    .split_once('/')
                    .ok_or_else(|| format!("--shard takes M/N\n{USAGE}"))?;
                let part: usize = part
                    .parse()
                    .ok()
                    .filter(|p| *p > 0)
                    .ok_or_else(|| format!("--shard part must be above 0\n{USAGE}"))?;
                let of: usize = of
                    .parse()
                    .ok()
                    .filter(|o| *o > 0 && *o <= u32::MAX as usize)
                    .ok_or_else(|| {
                        format!("--shard count must be between 1 and {}\n{USAGE}", u32::MAX)
                    })?;
                if part > of {
                    return Err(format!("--shard M/N needs M <= N\n{USAGE}"));
                }
                options.shard = Some((part - 1, of));
            }
            "--fail-on-skipped" => options.fail_on_skipped = true,
            "--fail-on-flaky" => options.fail_on_flaky = true,
            "--fail-on-all-issues" => options.fail_on_all_issues = true,
            "--no-fail-on-empty-test-suite" => options.no_fail_on_empty = true,
            "--profile" => options.profile = true,
            "--repeat" => {
                options.repeat = value("--repeat")?
                    .parse()
                    .ok()
                    .filter(|repeat| *repeat > 0)
                    .ok_or_else(|| format!("--repeat takes a whole number above 0\n{USAGE}"))?;
            }
            "--retries" => {
                options.retries = value("--retries")?
                    .parse()
                    .map_err(|_| format!("--retries takes a whole number >= 0\n{USAGE}"))?;
            }
            "--stop-on-failure" => options.stop_on_failure = true,
            "--update-snapshots" => options.update_snapshots = true,
            "--phpstan-init" => options.phpstan_init = true,
            "--watch" => options.watch = true,
            "--test-files-file" => {
                options.test_files_file = Some(PathBuf::from(value("--test-files-file")?))
            }
            "--run-test-id" => options.run_ids.push(value("--run-test-id")?),
            "--test-id-filter-file" => {
                let path = value("--test-id-filter-file")?;
                let text = fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
                for line in text.lines() {
                    let line = line.split('#').next().unwrap_or("").trim();
                    if !line.is_empty() {
                        options.run_ids.push(line.to_owned());
                    }
                }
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
            "--last-failed" => options.last_failed = true,
            "--coverage" => options.coverage = true,
            "--min" => {
                let value = value("--min")?
                    .parse::<f64>()
                    .ok()
                    .filter(|min| (0.0..=100.0).contains(min))
                    .ok_or_else(|| format!("--min takes a percentage from 0 to 100\n{USAGE}"))?;
                options.coverage_min = Some(value);
                options.coverage = true;
            }
            flag @ ("--coverage-clover"
            | "--coverage-openclover"
            | "--coverage-crap4j"
            | "--coverage-cobertura") => {
                let path = PathBuf::from(value(flag)?);
                let key = flag.trim_start_matches("--coverage-").to_owned();
                options.coverage_outputs.insert(key, path);
                options.coverage = true;
            }
            "--observe-types" => options.observe = true,
            "--list-tests" => options.list = Some(ListKind::Tests),
            "--list-test-ids" => options.list = Some(ListKind::Ids),
            "--list-test-files" => options.list = Some(ListKind::Files),
            "--list-tests-json" => options.list = Some(ListKind::Json),
            "--tag" => options.tags.push(value("--tag")?),
            "--exclude-tag" => options.exclude_tags.push(value("--exclude-tag")?),
            "--group" => options.groups.push(value("--group")?),
            "--exclude-group" => options.exclude_groups.push(value("--exclude-group")?),
            "--ref" => {
                let pair = value("--ref")?;
                if !pair.contains('=') {
                    return Err(format!("--ref takes KEY=VALUE\n{USAGE}"));
                }
                options.refs.push(pair);
            }
            "--exclude-ref" => {
                let pair = value("--exclude-ref")?;
                if !pair.contains('=') {
                    return Err(format!("--exclude-ref takes KEY=VALUE\n{USAGE}"));
                }
                options.exclude_refs.push(pair);
            }
            "--no-cache" => options.no_cache = true,
            "--lock-timeout" => {
                let seconds: f64 = value("--lock-timeout")?
                    .parse()
                    .map_err(|_| format!("--lock-timeout takes seconds\n{USAGE}"))?;
                if !seconds.is_finite() || seconds < 0.0 {
                    return Err(format!("--lock-timeout takes seconds >= 0\n{USAGE}"));
                }
                options.lock_timeout = Duration::from_secs_f64(seconds);
            }
            "--capabilities" => options.capabilities = true,
            "--only" => {
                let list = value("--only")?;
                for side in list.split(',') {
                    let side = side.trim().to_ascii_lowercase();
                    if side.is_empty() {
                        continue;
                    }
                    if !matches!(side.as_str(), "php" | "js") {
                        return Err(format!("--only takes php or js, got `{side}`\n{USAGE}"));
                    }
                    if !options.only.contains(&side) {
                        options.only.push(side);
                    }
                }
                if options.only.is_empty() {
                    return Err(format!("--only names no side\n{USAGE}"));
                }
            }
            "--no-gate" => options.no_gate = true,
            "--root" => options.root = PathBuf::from(value("--root")?),
            "--php" => options.php = value("--php")?,
            "--jobs" | "--parallel" => {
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
            path => {
                if let Some((base, at)) = path.rsplit_once(':')
                    && !base.is_empty()
                    && let Ok(line) = at.parse::<u64>()
                    && line > 0
                {
                    if options.line.is_some() {
                        return Err(format!("only one path:line can be given\n{USAGE}"));
                    }
                    options.line = Some(line);
                    options.paths.push(PathBuf::from(base));
                } else {
                    options.paths.push(PathBuf::from(path));
                }
            }
        }
    }
    if options.no_config && options.config.is_some() {
        return Err(format!(
            "--no-config and --config cannot be combined\n{USAGE}"
        ));
    }
    if options.line.is_some() && options.paths.len() != 1 {
        return Err(format!("path:line takes one path\n{USAGE}"));
    }
    options.root =
        paths::canonical(&options.root).map_err(|e| format!("{}: {e}", options.root.display()))?;
    if options.last_failed
        && (options.filter.is_some()
            || options.changed.is_some()
            || !options.related.is_empty()
            || !options.run_ids.is_empty()
            || options.test_files_file.is_some())
    {
        return Err(format!(
            "--last-failed cannot be combined with filters, explicit test selections, --changed, or --related\n{USAGE}"
        ));
    }
    if !options.run_ids.is_empty() {
        if options.filter.is_some() {
            return Err(format!(
                "--run-test-id and --filter cannot be combined\n{USAGE}"
            ));
        }
        options.filter = Some(test_ids_filter(&options.run_ids));
    }

    options
        .order
        .check()
        .map_err(|why| format!("{why}\n{USAGE}"))?;
    Ok(options)
}

pub(super) fn test_ids_filter(ids: &[String]) -> String {
    let escaped: Vec<String> = ids
        .iter()
        .map(|id| {
            let mut out = String::new();
            for ch in id.chars() {
                if matches!(
                    ch,
                    '.' | '*'
                        | '+'
                        | '?'
                        | '^'
                        | '$'
                        | '{'
                        | '}'
                        | '('
                        | ')'
                        | '|'
                        | '['
                        | ']'
                        | '\\'
                        | '#'
                        | '~'
                ) {
                    out.push('\\');
                }
                out.push(ch);
            }
            out
        })
        .collect();
    format!("~^(?:{})$~", escaped.join("|"))
}
