//! Glob patterns shared by discovery on every side: `*`, `**`, `?`, `[...]`,
//! `{a,b}` and optional `?(...)`. Paths are compared with `/` separators.

use std::collections::HashMap;

/// The literal directory prefix a glob must start with, with its trailing
/// `/`: `app/**/*.php` gives `app/`, `**/*.test.*` gives `""`. Discovery
/// starts its walk there instead of scanning the whole project.
pub fn root_prefix(pattern: &str) -> String {
    let normalized = pattern.replace('\\', "/");
    let pattern = normalized.strip_prefix("./").unwrap_or(&normalized);
    let end = pattern.find(['*', '?', '[', '{']).unwrap_or(pattern.len());
    let literal = &pattern[..end];
    match literal.rfind('/') {
        Some(at) => literal[..=at].to_owned(),
        None => String::new(),
    }
}

const MAX_GLOBS: usize = 256;

/// Whether `pattern` matches `text` (a path relative to the project root,
/// using `/` separators). Patterns starting with `./` are normalized.
pub fn matches(pattern: &str, text: &str) -> bool {
    let pattern = pattern.replace('\\', "/");
    let pattern = pattern.strip_prefix("./").unwrap_or(&pattern).to_owned();
    let text = text.replace('\\', "/");
    let text = text.strip_prefix("./").unwrap_or(&text);
    let mut patterns = vec![pattern];
    expand_braces(&mut patterns);
    expand_optional(&mut patterns);
    patterns.iter().take(MAX_GLOBS).any(|pattern| {
        let tokens = tokenize(pattern);
        matches_tokens(&tokens, &text.chars().collect::<Vec<_>>())
    })
}

fn expand_braces(patterns: &mut Vec<String>) {
    let Some(open) = patterns.iter().position(|pattern| {
        pattern
            .char_indices()
            .any(|(at, ch)| ch == '{' && matching(pattern, at, '{', '}').is_some())
    }) else {
        return;
    };
    let pattern = patterns.swap_remove(open);
    if patterns.len() >= MAX_GLOBS {
        patterns.push(pattern.clone());
        patterns.push(pattern);
        return;
    }
    let Some((start, end)) = pattern
        .char_indices()
        .find_map(|(at, ch)| (ch == '{').then_some((at, matching(&pattern, at, '{', '}')?)))
    else {
        patterns.push(pattern);
        return;
    };
    let inner = &pattern[start + 1..end];
    let alternatives = split_top(inner, ',');
    let mut expanded = Vec::new();
    for alternative in alternatives {
        let mut next = String::new();
        next.push_str(&pattern[..start]);
        next.push_str(&alternative);
        next.push_str(&pattern[end + 1..]);
        expanded.push(next);
    }
    patterns.extend(expanded);
    expand_braces(patterns);
}

fn expand_optional(patterns: &mut Vec<String>) {
    let Some(pattern) = patterns
        .iter()
        .find(|pattern| pattern.contains("?("))
        .cloned()
    else {
        return;
    };
    if patterns.len() >= MAX_GLOBS {
        return;
    }
    let Some(start) = pattern.find("?(") else {
        return;
    };
    let open = start + 1;
    let Some(end) = matching(&pattern, open, '(', ')') else {
        return;
    };
    let inner = &pattern[open + 1..end];
    let mut replacements = vec![String::new()];
    replacements.extend(split_top(inner, '|'));
    patterns.retain(|candidate| candidate != &pattern);
    for replacement in replacements {
        let mut next = String::new();
        next.push_str(&pattern[..start]);
        next.push_str(&replacement);
        next.push_str(&pattern[end + 1..]);
        if patterns.len() < MAX_GLOBS {
            patterns.push(next);
        }
    }
    expand_optional(patterns);
}

fn matching(text: &str, start: usize, open: char, close: char) -> Option<usize> {
    let mut depth = 0usize;
    for (at, ch) in text.char_indices().skip_while(|(at, _)| *at < start) {
        if ch == open {
            depth += 1;
        } else if ch == close {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return Some(at);
            }
        }
    }
    None
}

fn split_top(text: &str, separator: char) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut depth = 0usize;
    for ch in text.chars() {
        match ch {
            '(' | '{' | '[' => {
                depth += 1;
                current.push(ch);
            }
            ')' | '}' | ']' => {
                depth = depth.saturating_sub(1);
                current.push(ch);
            }
            _ if ch == separator && depth == 0 => {
                parts.push(std::mem::take(&mut current));
            }
            _ => current.push(ch),
        }
    }
    parts.push(current);
    parts
}

enum Token {
    Literal(char),
    AnyChar,
    AnyNonSlash,
    GlobStar,
    GlobStarDir,
    Class {
        negated: bool,
        ranges: Vec<(char, char)>,
    },
}

fn tokenize(pattern: &str) -> Vec<Token> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut tokens = Vec::new();
    let mut at = 0usize;
    while at < chars.len() {
        let ch = chars[at];
        match ch {
            '*' => {
                if chars.get(at + 1) == Some(&'*') {
                    if chars.get(at + 2) == Some(&'/') {
                        tokens.push(Token::GlobStarDir);
                        at += 3;
                    } else {
                        tokens.push(Token::GlobStar);
                        at += 2;
                    }
                } else {
                    tokens.push(Token::AnyNonSlash);
                    at += 1;
                }
            }
            '?' => {
                tokens.push(Token::AnyChar);
                at += 1;
            }
            '[' => {
                if let Some(close) = chars[at + 1..]
                    .iter()
                    .position(|c| *c == ']')
                    .map(|offset| at + 1 + offset)
                {
                    let mut content: Vec<char> = chars[at + 1..close].to_vec();
                    let negated = content.first().is_some_and(|c| matches!(c, '!' | '^'));
                    if negated {
                        content.remove(0);
                    }
                    let mut ranges = Vec::new();
                    let mut cursor = 0usize;
                    while cursor < content.len() {
                        if cursor + 2 < content.len() && content[cursor + 1] == '-' {
                            ranges.push((content[cursor], content[cursor + 2]));
                            cursor += 3;
                        } else {
                            ranges.push((content[cursor], content[cursor]));
                            cursor += 1;
                        }
                    }
                    tokens.push(Token::Class { negated, ranges });
                    at = close + 1;
                } else {
                    tokens.push(Token::Literal('['));
                    at += 1;
                }
            }
            '\\' => {
                if let Some(next) = chars.get(at + 1) {
                    tokens.push(Token::Literal(*next));
                    at += 2;
                } else {
                    tokens.push(Token::Literal('\\'));
                    at += 1;
                }
            }
            _ => {
                tokens.push(Token::Literal(ch));
                at += 1;
            }
        }
    }
    tokens
}

fn matches_tokens(tokens: &[Token], text: &[char]) -> bool {
    fn go(
        tokens: &[Token],
        text: &[char],
        ti: usize,
        tj: usize,
        memo: &mut HashMap<(usize, usize), bool>,
    ) -> bool {
        if let Some(answer) = memo.get(&(ti, tj)) {
            return *answer;
        }
        let answer = if ti == tokens.len() {
            tj == text.len()
        } else {
            match &tokens[ti] {
                Token::Literal(ch) => {
                    tj < text.len() && text[tj] == *ch && go(tokens, text, ti + 1, tj + 1, memo)
                }
                Token::AnyChar => {
                    tj < text.len() && text[tj] != '/' && go(tokens, text, ti + 1, tj + 1, memo)
                }
                Token::AnyNonSlash => {
                    let mut end = tj;
                    while end < text.len() && text[end] != '/' {
                        end += 1;
                    }
                    (tj..=end).any(|next| go(tokens, text, ti + 1, next, memo))
                }
                Token::GlobStar => {
                    (tj..=text.len()).any(|next| go(tokens, text, ti + 1, next, memo))
                }
                Token::GlobStarDir => {
                    go(tokens, text, ti + 1, tj, memo)
                        || (tj..text.len())
                            .any(|end| text[end] == '/' && go(tokens, text, ti + 1, end + 1, memo))
                }
                Token::Class { negated, ranges } => {
                    tj < text.len() && {
                        let included = ranges
                            .iter()
                            .any(|(low, high)| text[tj] >= *low && text[tj] <= *high);
                        (included != *negated) && go(tokens, text, ti + 1, tj + 1, memo)
                    }
                }
            }
        };
        memo.insert((ti, tj), answer);
        answer
    }
    go(tokens, text, 0, 0, &mut HashMap::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs_support_braces_optional_parts_classes_and_double_star() {
        assert!(matches("tests/**/*.test.mjs", "tests/a.test.mjs"));
        assert!(matches("tests/**/*.test.mjs", "tests/deep/a.test.mjs"));
        assert!(!matches("tests/*.test.mjs", "tests/deep/a.test.mjs"));
        assert!(matches("**/*.{test,spec}.{js,ts}", "a.spec.ts"));
        assert!(matches(
            "**/*.{test,spec}.?(c|m)[jt]s?(x)",
            "tests/a.test.mjs"
        ));
        assert!(matches("tests/[ab].mjs", "tests/a.mjs"));
        assert!(!matches("tests/[!ab].mjs", "tests/a.mjs"));
        assert!(matches("./tests/a.mjs", "tests/a.mjs"));
        assert_eq!("app/", root_prefix("app/**/*.php"));
        assert_eq!("tests/", root_prefix("tests/*.test.mjs"));
        assert_eq!("", root_prefix("**/*.test.*"));
        assert_eq!("", root_prefix("*.php"));
        assert_eq!("src/", root_prefix("./src/{a,b}.php"));
    }
}
