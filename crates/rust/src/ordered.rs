//! Crucible's own executor (D-047): each test run alone, in Crucible's
//! order, with the environment Cargo gives a running test.

use std::path::Path;

/// The variables Cargo sets for a running test of `package`, a `cargo
/// metadata` package: ✓ measured against `cargo test` 1.100.1. `inherited`
/// is the library path the run already has, kept after Cargo's folders.
pub fn cargo_env(
    package: &serde_json::Value,
    target_directory: &Path,
    sysroot: &Path,
    host: &str,
    inherited: Option<std::ffi::OsString>,
) -> Vec<(String, String)> {
    let text = |key: &str| package[key].as_str().unwrap_or_default().to_string();
    let manifest = text("manifest_path");
    let directory = Path::new(&manifest)
        .parent()
        .map(|directory| directory.display().to_string())
        .unwrap_or_default();
    let version = text("version");
    let (release, pre) = version.split_once('-').unwrap_or((&version, ""));
    let mut parts = release.split('.');
    let mut part = || parts.next().unwrap_or_default().to_string();
    let authors = package["authors"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|author| author.as_str())
        .collect::<Vec<_>>()
        .join(":");

    let mut env = vec![
        ("CARGO_MANIFEST_DIR".to_string(), directory),
        ("CARGO_MANIFEST_PATH".to_string(), manifest),
        ("CARGO_PKG_AUTHORS".to_string(), authors),
        ("CARGO_PKG_DESCRIPTION".to_string(), text("description")),
        ("CARGO_PKG_HOMEPAGE".to_string(), text("homepage")),
        ("CARGO_PKG_LICENSE".to_string(), text("license")),
        ("CARGO_PKG_LICENSE_FILE".to_string(), text("license_file")),
        ("CARGO_PKG_NAME".to_string(), text("name")),
        ("CARGO_PKG_README".to_string(), text("readme")),
        ("CARGO_PKG_REPOSITORY".to_string(), text("repository")),
        ("CARGO_PKG_RUST_VERSION".to_string(), text("rust_version")),
        ("CARGO_PKG_VERSION".to_string(), version.clone()),
        ("CARGO_PKG_VERSION_MAJOR".to_string(), part()),
        ("CARGO_PKG_VERSION_MINOR".to_string(), part()),
        ("CARGO_PKG_VERSION_PATCH".to_string(), part()),
        ("CARGO_PKG_VERSION_PRE".to_string(), pre.to_string()),
    ];

    // The folders Cargo puts first on the library search path.
    let folders = [
        target_directory.join("debug"),
        sysroot.join("lib").join("rustlib").join(host).join("lib"),
        sysroot.join("lib"),
    ];
    let variable = if cfg!(target_os = "macos") {
        "DYLD_FALLBACK_LIBRARY_PATH"
    } else if cfg!(windows) {
        "PATH"
    } else {
        "LD_LIBRARY_PATH"
    };
    let mut paths = folders.to_vec();
    if let Some(existing) = inherited {
        paths.extend(std::env::split_paths(&existing));
    }
    if let Ok(joined) = std::env::join_paths(paths) {
        env.push((variable.to_string(), joined.to_string_lossy().to_string()));
    }
    env
}

/// A nextest test's id (D-045), from its binary id and name: `app` is the
/// library, `app::api` an integration test, `app::bin/serve` a binary.
pub fn nextest_id(binary_id: &str, name: &str) -> Option<String> {
    let suite = match binary_id.split_once("::") {
        None => "lib".to_string(),
        Some((_, rest)) => match rest.split_once('/') {
            Some((kind @ ("bin" | "example" | "bench" | "test"), target)) => {
                format!("{kind}:{target}")
            }
            Some(_) => return None,
            None => format!("test:{rest}"),
        },
    };
    let package = binary_id.split("::").next()?;
    Some(format!("{package}/{suite}::{name}"))
}

/// The results of a `cargo test` run, each with its id (D-054): the k-th
/// `Running` or `Doc-tests` line cargo writes to stderr names the k-th
/// `running N tests` section the binaries write to stdout, and the binary's
/// artifact names its package and target. When the two counts differ, none
/// is returned, rather than a result under another test's id.
pub fn cargo_results(
    stdout: &str,
    stderr: &str,
    artifacts: &[crate::catalog::Artifact],
) -> Vec<(String, crate::order::Kept)> {
    use crate::catalog::Target;
    use crate::order::Kept;

    // Each binary cargo ran, in order: its package and target, if known.
    let binaries: Vec<Option<(String, Target)>> = stderr
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if let Some(crate_name) = line.strip_prefix("Doc-tests ") {
                // The library's crate name: the package's, `-` read as `_`.
                return Some(
                    artifacts
                        .iter()
                        .find(|artifact| {
                            artifact.target == Target::Lib
                                && artifact.package.replace('-', "_") == crate_name
                        })
                        .map(|artifact| (artifact.package.clone(), Target::Doc)),
                );
            }
            let path = line
                .strip_prefix("Running ")?
                .rsplit_once(" (")?
                .1
                .strip_suffix(')')?;
            Some(
                artifacts
                    .iter()
                    .find(|artifact| artifact.executable.ends_with(path))
                    .map(|artifact| (artifact.package.clone(), artifact.target.clone())),
            )
        })
        .collect();

    // Each binary's section of stdout: from its `running N tests` line on.
    // A section opens only after the previous one's `test result:`, so a
    // failing test's output cannot open one that is not there.
    let mut sections: Vec<Vec<&str>> = Vec::new();
    let mut closed = true;
    for line in stdout.lines() {
        let opening =
            line.starts_with("running ") && (line.ends_with(" test") || line.ends_with(" tests"));
        if closed && opening {
            sections.push(Vec::new());
            closed = false;
        } else if let Some(section) = sections.last_mut() {
            if line.starts_with("test result:") {
                closed = true;
            }
            section.push(line);
        }
    }
    if sections.len() != binaries.len() {
        return Vec::new();
    }

    let mut results = Vec::new();
    for (binary, lines) in binaries.into_iter().zip(sections) {
        let Some((package, target)) = binary else {
            continue;
        };
        // Libtest prints every result before `failures:`; what follows is
        // the failing tests' own output, which may look like a result.
        for line in lines.into_iter().take_while(|line| *line != "failures:") {
            let Some((name, outcome)) = line
                .strip_prefix("test ")
                .and_then(|rest| rest.split_once(" ... "))
            else {
                continue;
            };
            let kept = if outcome == "ok" {
                Kept::Passed
            } else if outcome.starts_with("ignored") {
                Kept::Skipped
            } else if outcome == "FAILED" {
                Kept::Failed
            } else {
                continue;
            };
            results.push((format!("{package}/{}::{name}", target.suite()), kept));
        }
    }
    results
}

/// A test's last result in a nextest run, for the history (D-047).
#[derive(Debug, Clone, PartialEq)]
pub struct Ran {
    pub id: String,
    pub outcome: crate::order::Kept,
    pub seconds: f64,
    pub flaky: bool,
    /// Every try's time: a retried test cost each attempt (D-048).
    pub spent: f64,
}

/// The slowest tests, at most `limit`, each with its time and its share of
/// all the tests' time (D-048); `None` for a run with no time.
pub fn profile(spent: &[(String, f64)], limit: usize) -> Option<String> {
    let total: f64 = spent.iter().map(|(_, seconds)| seconds).sum();
    if total <= 0.0 {
        return None;
    }
    let mut slowest = spent.to_vec();
    slowest.sort_by(|a, b| b.1.total_cmp(&a.1));
    Some(
        slowest
            .iter()
            .take(limit)
            .map(|(id, seconds)| {
                format!("{seconds:.3}s  {:>4.1}%  {id}\n", seconds / total * 100.0)
            })
            .collect(),
    )
}

/// Each test's last result in nextest's output, a pass after a failed try
/// marked flaky.
pub fn nextest_results(stderr: &str) -> Vec<Ran> {
    use crate::order::Kept;

    let mut results: Vec<Ran> = Vec::new();
    for line in stderr.lines() {
        let mut words = line.trim_start();
        let mut retried = false;
        if let Some(rest) = words.strip_prefix("TRY ") {
            let Some((attempt, rest)) = rest.split_once(' ') else {
                continue;
            };
            retried = attempt.parse::<u32>().is_ok_and(|attempt| attempt > 1);
            words = rest;
        }
        let Some((status, rest)) = words.split_once(' ') else {
            continue;
        };
        let outcome = match status {
            "PASS" => Kept::Passed,
            "FAIL" | "SIGSEGV" | "SIGABRT" | "SIGKILL" | "TIMEOUT" | "ABORT" => Kept::Failed,
            "SKIP" => Kept::Skipped,
            "FLAKY" => {
                if let Some(id) = test_of(rest)
                    && let Some(ran) = results.iter_mut().find(|ran| ran.id == id)
                {
                    ran.flaky = true;
                }
                continue;
            }
            _ => continue,
        };
        let Some(id) = test_of(rest) else {
            continue;
        };
        let seconds = rest
            .trim_start()
            .strip_prefix('[')
            .and_then(|rest| rest.split_once(']'))
            .and_then(|(time, _)| time.trim().strip_suffix('s'))
            .and_then(|time| time.parse().ok())
            .unwrap_or(0.0);
        let ran = Ran {
            id,
            outcome,
            seconds,
            flaky: retried && outcome == Kept::Passed,
            spent: seconds,
        };
        match results.iter_mut().find(|known| known.id == ran.id) {
            Some(known) => {
                let spent = known.spent + ran.spent;
                *known = Ran { spent, ..ran };
            }
            None => results.push(ran),
        }
    }
    results
}

/// The id in the rest of a nextest status line: `[ time ] (n/m) binary name`.
fn test_of(rest: &str) -> Option<String> {
    let (_, after) = rest.split_once("] ")?;
    let (_, after) = after.trim_start().split_once(") ")?;
    let (binary, name) = after.trim().split_once(' ')?;
    nextest_id(binary, name.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tests_environment_is_cargos() {
        let package = serde_json::json!({
            "name": "probe",
            "version": "1.2.3-beta.1",
            "authors": ["Ana <ana@example.com>", "Bo"],
            "description": "A probe",
            "homepage": null,
            "license": "MIT",
            "license_file": null,
            "readme": "README.md",
            "repository": null,
            "rust_version": "1.85",
            "manifest_path": "/w/probe/Cargo.toml",
        });

        let env = cargo_env(
            &package,
            Path::new("/w/target"),
            Path::new("/r/stable"),
            "x86_64-unknown-linux-gnu",
            None,
        );
        let get = |key: &str| {
            env.iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value.as_str())
        };

        assert_eq!(Some("/w/probe"), get("CARGO_MANIFEST_DIR"));
        assert_eq!(Some("/w/probe/Cargo.toml"), get("CARGO_MANIFEST_PATH"));
        assert_eq!(Some("probe"), get("CARGO_PKG_NAME"));
        assert_eq!(Some("1.2.3-beta.1"), get("CARGO_PKG_VERSION"));
        assert_eq!(Some("1"), get("CARGO_PKG_VERSION_MAJOR"));
        assert_eq!(Some("2"), get("CARGO_PKG_VERSION_MINOR"));
        assert_eq!(Some("3"), get("CARGO_PKG_VERSION_PATCH"));
        assert_eq!(Some("beta.1"), get("CARGO_PKG_VERSION_PRE"));
        assert_eq!(Some("Ana <ana@example.com>:Bo"), get("CARGO_PKG_AUTHORS"));
        assert_eq!(Some("A probe"), get("CARGO_PKG_DESCRIPTION"));
        assert_eq!(Some(""), get("CARGO_PKG_HOMEPAGE"));
        assert_eq!(Some("MIT"), get("CARGO_PKG_LICENSE"));
        assert_eq!(Some("README.md"), get("CARGO_PKG_README"));
        assert_eq!(Some("1.85"), get("CARGO_PKG_RUST_VERSION"));
        if cfg!(target_os = "linux") {
            assert_eq!(
                Some(
                    "/w/target/debug:/r/stable/lib/rustlib/x86_64-unknown-linux-gnu/lib:/r/stable/lib"
                ),
                get("LD_LIBRARY_PATH")
            );
        }
    }

    #[test]
    fn nextests_lines_give_each_tests_last_result() {
        use crate::order::Kept;

        let stderr = "\
        PASS [   0.016s] (1/4) probe tests::quick
  TRY 1 FAIL [   0.005s] (───) probe::flaky sometimes
    test sometimes ... FAILED
  TRY 2 PASS [   0.004s] (2/4) probe::flaky sometimes
        FAIL [   1.250s] (3/4) probe::api posts
        SKIP [         ] (───) probe tests::later
     Summary [   0.011s] 3 tests run: 2 passed (1 flaky), 1 failed, 1 skipped
   FLAKY 2/3 [   0.004s] (2/4) probe::flaky sometimes
";
        let ran = |id: &str, outcome, seconds, flaky, spent| Ran {
            id: id.to_string(),
            outcome,
            seconds,
            flaky,
            spent,
        };

        assert_eq!(
            vec![
                ran("probe/lib::tests::quick", Kept::Passed, 0.016, false, 0.016),
                ran(
                    "probe/test:flaky::sometimes",
                    Kept::Passed,
                    0.004,
                    true,
                    0.005 + 0.004
                ),
                ran("probe/test:api::posts", Kept::Failed, 1.25, false, 1.25),
                ran("probe/lib::tests::later", Kept::Skipped, 0.0, false, 0.0),
            ],
            nextest_results(stderr)
        );
    }

    #[test]
    fn the_profile_lists_the_slowest_with_their_share() {
        let spent = (1..=12)
            .map(|n| (format!("app/lib::t{n:02}"), n as f64 / 10.0))
            .collect::<Vec<_>>();

        let listed = profile(&spent, 10).expect("a profile");
        let lines = listed.lines().collect::<Vec<_>>();
        // 7.8 s in all: t12 is 1.2 s, 15.4%.
        assert_eq!(10, lines.len());
        assert_eq!("1.200s  15.4%  app/lib::t12", lines[0]);
        assert_eq!("0.300s   3.8%  app/lib::t03", lines[9]);

        assert_eq!(None, profile(&[], 10));
        assert_eq!(None, profile(&[("app/lib::a".to_string(), 0.0)], 10));
    }

    #[test]
    fn a_nextest_binary_id_names_its_target() {
        assert_eq!(
            Some("app/lib::tests::adds".to_string()),
            nextest_id("app", "tests::adds")
        );
        assert_eq!(
            Some("app/test:api::posts".to_string()),
            nextest_id("app::api", "posts")
        );
        assert_eq!(
            Some("app/bin:serve::boots".to_string()),
            nextest_id("app::bin/serve", "boots")
        );
        assert_eq!(
            Some("app/example:demo::runs".to_string()),
            nextest_id("app::example/demo", "runs")
        );
        assert_eq!(
            Some("app/bench:speed::fast".to_string()),
            nextest_id("app::bench/speed", "fast")
        );
    }

    fn artifact(
        package: &str,
        target: crate::catalog::Target,
        executable: &str,
    ) -> crate::catalog::Artifact {
        crate::catalog::Artifact {
            package: package.to_string(),
            target,
            source: std::path::PathBuf::from("src/lib.rs"),
            executable: std::path::PathBuf::from(executable),
        }
    }

    const STDERR: &str = "\
   Compiling my-app v0.1.0 (/w/my-app)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.40s
     Running unittests src/lib.rs (target/debug/deps/my_app-1a2b)
     Running tests/api.rs (target/debug/deps/api-3c4d)
   Doc-tests my_app
";

    const STDOUT: &str = "
running 3 tests
test tests::quick ... ok
test tests::later ... ignored, todo: wire the cart
test tests::broken ... FAILED

failures:

---- tests::broken stdout ----
running 1 test
test tests::nested ... ok

test result: FAILED. 1 passed; 1 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.30s


running 1 test
test outside ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test src/lib.rs - three (line 12) ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

";

    fn artifacts() -> Vec<crate::catalog::Artifact> {
        vec![
            artifact(
                "my-app",
                crate::catalog::Target::Lib,
                "/w/target/debug/deps/my_app-1a2b",
            ),
            artifact(
                "my-app",
                crate::catalog::Target::Test("api".to_string()),
                "/w/target/debug/deps/api-3c4d",
            ),
        ]
    }

    #[test]
    fn each_cargo_result_is_named_by_the_binary_running_it() {
        use crate::order::Kept;
        assert_eq!(
            vec![
                ("my-app/lib::tests::quick".to_string(), Kept::Passed),
                ("my-app/lib::tests::later".to_string(), Kept::Skipped),
                ("my-app/lib::tests::broken".to_string(), Kept::Failed),
                ("my-app/test:api::outside".to_string(), Kept::Passed),
                (
                    "my-app/doc::src/lib.rs - three (line 12)".to_string(),
                    Kept::Passed
                ),
            ],
            cargo_results(STDOUT, STDERR, &artifacts())
        );
    }

    #[test]
    fn sections_that_do_not_pair_with_their_binaries_name_nothing() {
        let one_binary_short = STDERR.replace("   Doc-tests my_app\n", "");
        assert!(cargo_results(STDOUT, &one_binary_short, &artifacts()).is_empty());

        let unknown = cargo_results(STDOUT, STDERR, &artifacts()[..1]);
        assert!(
            unknown.iter().all(|(id, _)| !id.contains("outside")),
            "{unknown:?}"
        );
    }
}
