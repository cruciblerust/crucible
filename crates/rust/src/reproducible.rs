//! `--reproducible` (D-041): what time decides in what Crucible writes for
//! machines is left out, and every timestamp is the source's date.

/// `SOURCE_DATE_EPOCH`'s seconds, or `None` when it is unset or not a count.
pub fn source_date_epoch() -> Option<u64> {
    parse_epoch(std::env::var("SOURCE_DATE_EPOCH").ok().as_deref())
}

fn parse_epoch(raw: Option<&str>) -> Option<u64> {
    let raw = raw?;
    if raw.is_empty() || !raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    raw.parse().ok()
}

/// The seconds a timestamp carries: the run's own, or under the flag the
/// source's date and the epoch when the environment names none.
pub fn stamp(reproducible: bool, epoch: Option<u64>, now: u64) -> u64 {
    if reproducible {
        epoch.unwrap_or(0)
    } else {
        now
    }
}

/// Tool output with what the run's timing decides left out.
pub fn untimed_output(text: &str) -> String {
    let mut out = text
        .lines()
        .filter_map(untimed_line)
        .collect::<Vec<_>>()
        .join("\n");
    if text.ends_with('\n') && !out.is_empty() {
        out.push('\n');
    }
    out
}

/// One line without its times, or `None` for a line that holds only times.
fn untimed_line(line: &str) -> Option<String> {
    let trimmed = line.trim_start();

    // rustdoc's merged doctests: `all doctests ran in 0.54s; … took 0.53s`.
    if trimmed.starts_with("all doctests ran in ") {
        return None;
    }

    let mut line = line.to_string();

    // libtest: `…; 0 filtered out; finished in 0.03s`.
    if let Some(start) = line.find("; finished in ") {
        line.truncate(start);
    }

    // cargo: `Finished `test` profile [...] target(s) in 0.25s` (or `1m 02s`).
    if trimmed.starts_with("Finished ")
        && let Some(start) = line.rfind(" in ")
        && is_elapsed(&line[start + 4..])
    {
        line.truncate(start);
    }

    // A panic: `thread 'name' (21001) panicked at …`.
    if let Some(start) = line.find("' (")
        && let Some(end) = line[start + 3..].find(") panicked")
        && line[start + 3..start + 3 + end]
            .bytes()
            .all(|byte| byte.is_ascii_digit())
    {
        line.replace_range(start + 1..start + 3 + end + 1, "");
    }

    // rustdoc compiles a doctest in a directory with a random name:
    // `panicked at /tmp/rustdoctestBMjsiM/doctest_bundle_2024.rs:6:1:`.
    if let Some(found) = line.find("/rustdoctest")
        && let Some(start) = line[..found].rfind(' ')
        && let Some(end) = line[found + 1..].find('/')
    {
        line.replace_range(start + 1..found + 1 + end + 1, "");
    }

    // nextest: `Nextest run ID <uuid> with nextest profile: default`.
    if let Some(rest) = trimmed.strip_prefix("Nextest run ID ")
        && let Some((_, profile)) = rest.split_once(' ')
    {
        let indent = &line[..line.len() - trimmed.len()];
        line = format!("{indent}Nextest run {profile}");
    }

    // nextest status lines and the summary: `FAIL [   0.019s] (1/5) name`.
    let status = crate::runner::nextest_status_key(&line).is_some()
        || line.trim_start().starts_with("Summary [");
    if status {
        line = without_status_time(&line);
    }

    Some(line)
}

/// A nextest status line without its `[time] ` and `(k/n) `.
fn without_status_time(line: &str) -> String {
    let Some(open) = line.find(" [") else {
        return line.to_string();
    };
    let Some(close) = line[open..].find("] ") else {
        return line.to_string();
    };
    let mut rest = &line[open + close + 2..];
    if let Some(counter) = rest.strip_prefix('(')
        && let Some((count, after)) = counter.split_once(") ")
        && count.split('/').count() == 2
        && count
            .split('/')
            .all(|part| part.bytes().all(|byte| byte.is_ascii_digit()))
    {
        rest = after;
    }
    format!("{} {rest}", &line[..open])
}

/// cargo's elapsed time: `0.25s`, `1m 02s`, `1h 01m 02s`.
fn is_elapsed(text: &str) -> bool {
    !text.is_empty()
        && text.ends_with('s')
        && text.split(' ').all(|part| {
            part.len() > 1
                && part[..part.len() - 1]
                    .bytes()
                    .all(|b| b.is_ascii_digit() || b == b'.')
        })
}

/// llvm-cov's Cobertura with its `timestamp` set to `stamp`.
pub fn restamp_cobertura(xml: &str, stamp: u64) -> String {
    let Some(element) = xml.find("<coverage ") else {
        return xml.to_string();
    };
    let Some(attribute) = xml[element..].find(" timestamp=\"") else {
        return xml.to_string();
    };
    let value = element + attribute + " timestamp=\"".len();
    let Some(length) = xml[value..].find('"') else {
        return xml.to_string();
    };
    format!("{}{stamp}{}", &xml[..value], &xml[value + length..])
}

/// llvm-cov's HTML page without its `Created:` heading.
pub fn undate_html(html: &str) -> String {
    let Some(start) = html.find("<h4>Created: ") else {
        return html.to_string();
    };
    let Some(length) = html[start..].find("</h4>") else {
        return html.to_string();
    };
    format!(
        "{}{}",
        &html[..start],
        &html[start + length + "</h4>".len()..]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_source_date_is_a_count_of_seconds() {
        assert_eq!(Some(1_700_000_000), parse_epoch(Some("1700000000")));
        assert_eq!(Some(0), parse_epoch(Some("0")));
        assert_eq!(None, parse_epoch(None));
        assert_eq!(None, parse_epoch(Some("")));
        assert_eq!(None, parse_epoch(Some("-1")));
        assert_eq!(None, parse_epoch(Some("17e8")));
    }

    #[test]
    fn a_reproducible_stamp_is_the_source_date_or_the_epoch() {
        assert_eq!(
            1_796_742_358,
            stamp(false, Some(1_700_000_000), 1_796_742_358)
        );
        assert_eq!(
            1_700_000_000,
            stamp(true, Some(1_700_000_000), 1_796_742_358)
        );
        assert_eq!(0, stamp(true, None, 1_796_742_358));
    }

    #[test]
    fn libtest_and_cargo_lose_their_times() {
        assert_eq!(
            "test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out",
            untimed_output(
                "test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.03s"
            )
        );
        assert_eq!(
            "    Finished `test` profile [unoptimized + debuginfo] target(s)",
            untimed_output(
                "    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.25s"
            )
        );
        assert_eq!(
            "    Finished `test` profile [unoptimized + debuginfo] target(s)",
            untimed_output(
                "    Finished `test` profile [unoptimized + debuginfo] target(s) in 1m 02s"
            )
        );
    }

    #[test]
    fn rustdocs_timing_line_is_left_out() {
        assert_eq!(
            "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n",
            untimed_output(
                "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n\
                 all doctests ran in 0.54s; merged doctests compilation took 0.53s\n"
            )
        );
    }

    #[test]
    fn a_panic_loses_its_thread_id() {
        assert_eq!(
            "thread 'tests::breaks' panicked at src/lib.rs:6:27:",
            untimed_output("thread 'tests::breaks' (21001) panicked at src/lib.rs:6:27:")
        );
        assert_eq!(
            "    thread 'more::b1' panicked at src/lib.rs:10:23:",
            untimed_output("    thread 'more::b1' (26321) panicked at src/lib.rs:10:23:")
        );
    }

    #[test]
    fn a_doctest_panic_loses_rustdocs_random_directory() {
        assert_eq!(
            "thread 'main' panicked at doctest_bundle_2024.rs:6:1:",
            untimed_output(
                "thread 'main' panicked at /tmp/rustdoctestBMjsiM/doctest_bundle_2024.rs:6:1:"
            )
        );
        assert_eq!(
            "    thread 'main' panicked at doctest_bundle_2024.rs:6:1:",
            untimed_output(
                "    thread 'main' (4417) panicked at /var/tmp/x/rustdoctest7wFlZe/doctest_bundle_2024.rs:6:1:"
            )
        );
        assert_eq!(
            "thread 'tests::breaks' panicked at src/lib.rs:6:27:",
            untimed_output("thread 'tests::breaks' panicked at src/lib.rs:6:27:")
        );
    }

    #[test]
    fn nextest_status_lines_lose_their_times_counters_and_run_id() {
        let output = untimed_output(
            " Nextest run ID bfc4404f-0d4d-43d5-94d2-15c729d7ea00 with nextest profile: default\n\
             \x20       FAIL [   0.019s] (1/5) repro tests::breaks\n\
             \x20       PASS [   0.052s] (5/5) repro tests::adds\n\
             \x20       SLOW [> 60.000s] (3/5) repro more::slow\n\
             \x20    Summary [   0.053s] 5 tests run: 1 passed, 4 failed, 0 skipped\n\
             \x20   output that says (1/5) [   0.019s] stays",
        );

        assert_eq!(
            " Nextest run with nextest profile: default\n\
             \x20       FAIL repro tests::breaks\n\
             \x20       PASS repro tests::adds\n\
             \x20       SLOW repro more::slow\n\
             \x20    Summary 5 tests run: 1 passed, 4 failed, 0 skipped\n\
             \x20   output that says (1/5) [   0.019s] stays",
            output
        );
    }

    #[test]
    fn cobertura_carries_the_given_stamp() {
        let xml = "<?xml version=\"1.0\" ?>\n<!DOCTYPE coverage SYSTEM \"https://cobertura.sourceforge.net/xml/coverage-04.dtd\">\n<coverage branch-rate=\"0\" lines-valid=\"1\" timestamp=\"1796743384\" version=\"2.0.3\">\n<sources/>\n</coverage>\n";

        assert_eq!(
            xml.replace("1796743384", "1700000000"),
            restamp_cobertura(xml, 1_700_000_000)
        );
        assert_eq!(xml.replace("1796743384", "0"), restamp_cobertura(xml, 0));
    }

    #[test]
    fn html_loses_its_created_heading() {
        let html =
            "<body><h2>Coverage Report</h2><h4>Created: 2026-12-08 16:22</h4><p>Click</p></body>";

        assert_eq!(
            "<body><h2>Coverage Report</h2><p>Click</p></body>",
            undate_html(html)
        );
    }
}
