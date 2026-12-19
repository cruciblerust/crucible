//! What stays on screen after a run: the passed tests as a tree of folders
//! and files, each with its count, time and share of the run, and the
//! verdict. Crucible PHP's (`FoldingTree`, `ConsoleReporter::verdict`).
//!
//! The tree: a file's tests under it, folders above, a folder holding only
//! one folder and no file named with it (`tests/unit`), the slowest first.
//! Each share is of the passed tests' time together. Among siblings, those
//! under 1% of it fold into one closing line,
//! unless only one would, or one holds a test that did not pass: what the
//! problems name never folds away.

use std::collections::BTreeMap;

use crate::screen::{Color, Style};

/// One finished test: its id (`<file>::<name>`), outcome and seconds.
pub struct Finished<'a> {
    pub id: &'a str,
    pub outcome: &'a str,
    pub duration: f64,
}

#[derive(Default)]
struct Node {
    /// Passed tests and their time under it.
    passed: usize,
    time: f64,
    /// Whether a test under it did not pass.
    flagged: bool,
    children: BTreeMap<String, Node>,
}

impl Node {
    fn add(&mut self, path: &[&str], outcome: &str, duration: f64) {
        if outcome == "pass" || outcome == "cached" {
            self.passed += 1;
            self.time += duration;
        } else if outcome != "skip" {
            self.flagged = true;
        }
        if let Some((first, rest)) = path.split_first() {
            self.children
                .entry((*first).to_owned())
                .or_default()
                .add(rest, outcome, duration);
        }
    }

    /// A child that is the only one, with no test of its own, joins its
    /// name: `tests` holding only `unit` is `tests/unit`.
    fn collapsed(mut self, mut label: String) -> (String, Self) {
        while self.children.len() == 1 {
            let (name, child) = self.children.pop_first().expect("one child");
            if child.children.is_empty() {
                // A file: it stays a row of its own.
                self.children.insert(name, child);
                break;
            }
            label = format!("{label}/{name}");
            self = child;
        }
        (label, self)
    }
}

/// A file's name as the tree shows it: its test suffix taken off.
fn shown(name: &str) -> String {
    for suffix in [".crucible.md", ".php"] {
        if let Some(stem) = name.strip_suffix(suffix) {
            return stem.to_owned();
        }
    }
    for marker in [".test.", ".spec."] {
        if let Some(at) = name.rfind(marker) {
            return name[..at + marker.len() - 1].to_owned();
        }
    }
    name.to_owned()
}

/// The passed tree as lines, each its text and style runs; empty when no
/// test passed. `colors` styles it.
pub fn passed_tree(tests: &[Finished<'_>], colors: bool) -> Vec<String> {
    let mut root = Node::default();
    for test in tests {
        let file = test.id.split("::").next().unwrap_or(test.id);
        let path: Vec<&str> = file.split('/').filter(|part| !part.is_empty()).collect();
        root.add(&path, test.outcome, test.duration);
    }
    if root.passed == 0 {
        return Vec::new();
    }
    let paint = |text: &str, color: Color| {
        if colors {
            format!("\x1b[{}m{text}\x1b[0m", sgr(color))
        } else {
            text.to_owned()
        }
    };
    let mut lines = vec![
        paint("Passed", Color::Green),
        format!("{:<36}{:>6}{:>10}   share", "", "tests", "time"),
    ];
    // A share is of the passed tests' own time: a run's is mostly starting
    // its workers, which no test owns.
    let run = root.time.max(f64::EPSILON);
    let top: Vec<(String, Node)> = root
        .children
        .into_iter()
        .map(|(name, node)| node.collapsed(name))
        .collect();
    branch(top, "", run, &mut lines, &paint);
    lines
}

fn sgr(color: Color) -> &'static str {
    match color {
        Color::Green => "32",
        Color::Yellow => "33",
        Color::Red => "31",
        Color::DarkGray => "90",
        _ => "39",
    }
}

fn row(prefix: &str, label: &str, passed: usize, time: f64, run: f64) -> String {
    const SHARE: usize = 12;
    let filled = ((time / run) * SHARE as f64).round().min(SHARE as f64) as usize;
    let name = format!("{prefix}{label}");
    let name = crate::screen::truncate(&name, 35);
    format!(
        "{name:<36}{passed:>6}{:>9.3}s   {}{}",
        time,
        "█".repeat(filled),
        "·".repeat(SHARE - filled)
    )
}

fn branch(
    nodes: Vec<(String, Node)>,
    indent: &str,
    run: f64,
    lines: &mut Vec<String>,
    paint: &dyn Fn(&str, Color) -> String,
) {
    let mut nodes: Vec<(String, Node)> = nodes
        .into_iter()
        .filter(|(_, n)| n.passed > 0 || n.flagged)
        .collect();
    nodes.sort_by(|a, b| b.1.time.total_cmp(&a.1.time).then_with(|| a.0.cmp(&b.0)));
    let (mut visible, mut folded): (Vec<_>, Vec<_>) = nodes
        .into_iter()
        .partition(|(_, node)| node.flagged || node.time >= run * 0.01);
    if folded.len() == 1 || visible.is_empty() {
        visible.append(&mut folded);
        visible.sort_by(|a, b| b.1.time.total_cmp(&a.1.time).then_with(|| a.0.cmp(&b.0)));
    }
    let count = visible.len() + usize::from(!folded.is_empty());
    for (i, (label, node)) in visible.into_iter().enumerate() {
        let last = i + 1 == count;
        let (branch_mark, child_indent) = match (indent.is_empty() && count == 1, last) {
            (true, _) => (String::new(), String::new()),
            (false, true) => (format!("{indent}└─ "), format!("{indent}   ")),
            (false, false) => (format!("{indent}├─ "), format!("{indent}│  ")),
        };
        let label = if node.children.is_empty() {
            shown(&label)
        } else {
            label
        };
        lines.push(row(&branch_mark, &label, node.passed, node.time, run));
        if !node.children.is_empty() {
            let children = node
                .children
                .into_iter()
                .map(|(name, child)| child.collapsed(name))
                .collect();
            branch(children, &child_indent, run, lines, paint);
        }
    }
    if !folded.is_empty() {
        let passed: usize = folded.iter().map(|(_, n)| n.passed).sum();
        let time: f64 = folded.iter().map(|(_, n)| n.time).sum();
        let mark = if indent.is_empty() && count == 1 {
            String::new()
        } else {
            format!("{indent}└─ ")
        };
        lines.push(row(
            &mark,
            &format!("{} under 1%", folded.len()),
            passed,
            time,
            run,
        ));
        let names: Vec<String> = folded
            .iter()
            .map(|(label, node)| {
                let label = if node.children.is_empty() {
                    shown(label)
                } else {
                    label.clone()
                };
                format!("{label} {}", node.passed)
            })
            .collect();
        let mut current = String::new();
        for name in names {
            if !current.is_empty() && current.chars().count() + name.chars().count() + 5 > 60 {
                lines.push(paint(&format!("{indent}      {current}"), Color::DarkGray));
                current.clear();
            }
            if !current.is_empty() {
                current.push_str("  ·  ");
            }
            current.push_str(&name);
        }
        if !current.is_empty() {
            lines.push(paint(&format!("{indent}      {current}"), Color::DarkGray));
        }
    }
}

/// The last line, in PHP Crucible's words and order: `ERRORS!` over
/// `FAILURES!` over `OK, but there were issues!` (incomplete, risky) over
/// `OK, but some tests were skipped!` over `OK`. `broken` counts files
/// that did not load, `checks` checks that failed.
pub fn verdict(
    counts: &BTreeMap<String, u64>,
    broken: usize,
    checks: usize,
) -> (&'static str, Style) {
    let has = |outcome: &str| counts.get(outcome).is_some_and(|n| *n > 0);
    if has("error") || broken > 0 {
        ("ERRORS!", Style::fg(Color::Red))
    } else if has("fail") || checks > 0 {
        ("FAILURES!", Style::fg(Color::Red))
    } else if has("incomplete")
        || has("risky")
        || counts.keys().any(|k| {
            !matches!(
                k.as_str(),
                "pass" | "cached" | "skip" | "fail" | "error" | "incomplete" | "risky"
            )
        })
    {
        ("OK, but there were issues!", Style::fg(Color::Yellow))
    } else if has("skip") {
        ("OK, but some tests were skipped!", Style::fg(Color::Yellow))
    } else {
        ("OK", Style::fg(Color::Green))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t<'a>(id: &'a str, outcome: &'a str, duration: f64) -> Finished<'a> {
        Finished {
            id,
            outcome,
            duration,
        }
    }

    #[test]
    fn the_tree_joins_lone_folders_shows_files_and_folds_the_tail() {
        let tests = [
            t("tests/unit/slow.test.ts::a", "pass", 0.300),
            t("tests/unit/slow.test.ts::b", "pass", 0.200),
            t("tests/feature/Http.crucible.md::get", "pass", 0.100),
            t("tests/tiny/a.test.mjs::x", "pass", 0.0001),
            t("tests/tiny2/b.test.mjs::y", "pass", 0.0001),
            t("tests/tiny3/c.test.mjs::z", "pass", 0.0001),
        ];
        let lines = passed_tree(&tests, false);
        let text = lines.join("\n");
        assert_eq!(lines[0], "Passed");
        assert!(text.contains("tests "), "{text}");
        assert!(text.contains("├─ unit"), "{text}");
        assert!(text.contains("│  └─ slow.test "), "{text}");
        assert!(text.contains("├─ feature"), "{text}");
        assert!(text.contains("└─ 3 under 1%"), "{text}");
        assert!(text.contains("tiny 1  ·  tiny2 1  ·  tiny3 1"), "{text}");
    }

    #[test]
    fn a_folder_holding_a_problem_never_folds() {
        let tests = [
            t("a/big.test.ts::x", "pass", 1.0),
            t("b/one.test.ts::x", "pass", 0.0001),
            t("b/one.test.ts::y", "fail", 0.0001),
            t("c/two.test.ts::x", "pass", 0.0001),
            t("d/three.test.ts::x", "pass", 0.0001),
        ];
        let text = passed_tree(&tests, false).join("\n");
        assert!(text.contains("├─ b "), "{text}");
        assert!(text.contains("2 under 1%"), "{text}");
    }

    #[test]
    fn no_passed_test_draws_no_tree() {
        assert!(passed_tree(&[t("a.test.ts::x", "fail", 0.1)], false).is_empty());
    }

    #[test]
    fn the_verdict_follows_php_crucibles_order() {
        let counts = |pairs: &[(&str, u64)]| -> BTreeMap<String, u64> {
            pairs.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect()
        };
        assert_eq!(
            "ERRORS!",
            verdict(&counts(&[("error", 1), ("fail", 1)]), 0, 0).0
        );
        assert_eq!("ERRORS!", verdict(&counts(&[("pass", 1)]), 1, 0).0);
        assert_eq!(
            "FAILURES!",
            verdict(&counts(&[("fail", 1), ("risky", 1)]), 0, 0).0
        );
        assert_eq!("FAILURES!", verdict(&counts(&[("pass", 1)]), 0, 1).0);
        assert_eq!(
            "OK, but there were issues!",
            verdict(&counts(&[("risky", 1), ("skip", 1)]), 0, 0).0
        );
        assert_eq!(
            "OK, but some tests were skipped!",
            verdict(&counts(&[("pass", 1), ("skip", 1)]), 0, 0).0
        );
        assert_eq!("OK", verdict(&counts(&[("pass", 3)]), 0, 0).0);
    }
}
