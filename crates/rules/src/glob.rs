//! Glob patterns shared by discovery on every side: `*`, `**`, `?`, `[...]`,
//! `{a,b}` and optional `?(...)`. Paths are compared with `/` separators.

use std::borrow::Cow;

/// The literal directory prefix a glob must start with, with its trailing
/// `/`: `app/**/*.php` gives `app/`, `**/*.test.*` gives `""`. Discovery
/// starts its walk there instead of scanning the whole project.
pub fn root_prefix(pattern: &str) -> String {
    let normalized = normalize(pattern);
    let end = normalized
        .find(['*', '?', '[', '{'])
        .unwrap_or(normalized.len());
    let literal = &normalized[..end];
    match literal.rfind('/') {
        Some(at) => literal[..=at].to_owned(),
        None => String::new(),
    }
}

fn normalize(pattern: &str) -> Cow<'_, str> {
    let normalized: Cow<'_, str> = if pattern.contains('\\') {
        Cow::Owned(pattern.replace('\\', "/"))
    } else {
        Cow::Borrowed(pattern)
    };
    match normalized.strip_prefix("./") {
        Some(rest) => Cow::Owned(rest.to_owned()),
        None => normalized,
    }
}

const MAX_GLOBS: usize = 256;

/// A compiled glob pattern: brace and optional parts expanded and tokens
/// built once, so matching many paths against one pattern costs no parsing.
#[derive(Debug, Clone)]
pub struct Glob {
    alternatives: Vec<Vec<Token>>,
    literal: Option<String>,
}

impl Glob {
    /// Compiles `pattern`; patterns starting with `./` are normalized.
    pub fn new(pattern: &str) -> Self {
        let normalized = normalize(pattern);
        let mut patterns = vec![normalized.into_owned()];
        expand_braces(&mut patterns);
        expand_optional(&mut patterns);
        let alternatives: Vec<Vec<Token>> = patterns
            .iter()
            .take(MAX_GLOBS)
            .map(|pattern| tokenize(pattern))
            .collect();
        let literal = match alternatives.as_slice() {
            [tokens] => tokens
                .iter()
                .map(|token| match token {
                    Token::Literal(ch) => Some(*ch),
                    _ => None,
                })
                .collect::<Option<String>>(),
            _ => None,
        };
        Self {
            alternatives,
            literal,
        }
    }

    /// Whether the compiled pattern matches `text` (a path relative to the
    /// project root, using `/` separators). A leading `./` is normalized.
    pub fn is_match(&self, text: &str) -> bool {
        let normalized: Cow<'_, str> = if text.contains('\\') {
            Cow::Owned(text.replace('\\', "/"))
        } else {
            Cow::Borrowed(text)
        };
        let text = normalized.strip_prefix("./").unwrap_or(&normalized);
        if let Some(literal) = &self.literal {
            return literal == text;
        }
        let chars: Vec<char> = text.chars().collect();
        self.alternatives
            .iter()
            .any(|tokens| matches_tokens(tokens, &chars))
    }
}

/// Whether `pattern` matches `text` (a path relative to the project root,
/// using `/` separators). Patterns starting with `./` are normalized.
///
/// Prefer [`Glob`] when matching more than one path against the same pattern.
pub fn matches(pattern: &str, text: &str) -> bool {
    Glob::new(pattern).is_match(text)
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

#[derive(Debug, Clone)]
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
    let width = text.len() + 1;
    // 0 unknown, 1 false, 2 true.
    let mut memo = vec![0u8; (tokens.len() + 1) * width];

    fn go(
        tokens: &[Token],
        text: &[char],
        width: usize,
        ti: usize,
        tj: usize,
        memo: &mut [u8],
    ) -> bool {
        let cell = ti * width + tj;
        match memo[cell] {
            1 => return false,
            2 => return true,
            _ => {}
        }
        let answer = if ti == tokens.len() {
            tj == text.len()
        } else {
            match &tokens[ti] {
                Token::Literal(ch) => {
                    tj < text.len()
                        && text[tj] == *ch
                        && go(tokens, text, width, ti + 1, tj + 1, memo)
                }
                Token::AnyChar => {
                    tj < text.len()
                        && text[tj] != '/'
                        && go(tokens, text, width, ti + 1, tj + 1, memo)
                }
                Token::AnyNonSlash => {
                    let mut end = tj;
                    while end < text.len() && text[end] != '/' {
                        end += 1;
                    }
                    (tj..=end).any(|next| go(tokens, text, width, ti + 1, next, memo))
                }
                Token::GlobStar => {
                    (tj..=text.len()).any(|next| go(tokens, text, width, ti + 1, next, memo))
                }
                Token::GlobStarDir => {
                    go(tokens, text, width, ti + 1, tj, memo)
                        || (tj..text.len()).any(|end| {
                            text[end] == '/' && go(tokens, text, width, ti + 1, end + 1, memo)
                        })
                }
                Token::Class { negated, ranges } => {
                    tj < text.len() && {
                        let included = ranges
                            .iter()
                            .any(|(low, high)| text[tj] >= *low && text[tj] <= *high);
                        (included != *negated) && go(tokens, text, width, ti + 1, tj + 1, memo)
                    }
                }
            }
        };
        memo[cell] = if answer { 2 } else { 1 };
        answer
    }

    go(tokens, text, width, 0, 0, &mut memo)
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

    #[test]
    fn a_compiled_glob_matches_like_the_one_shot_function() {
        let patterns = [
            "tests/**/*.test.mjs",
            "**/*.{test,spec}.{js,ts}",
            "**/*.{test,spec}.?(c|m)[jt]s?(x)",
            "tests/[!ab].mjs",
            "./src/*.php",
            "plain/path.txt",
        ];
        let paths = [
            "tests/a.test.mjs",
            "tests/deep/a.test.mjs",
            "tests/a.spec.ts",
            "tests/a.mjs",
            "tests/c.mjs",
            "src/lib.php",
            "other/lib.php",
            "plain/path.txt",
            "./plain/path.txt",
            "plain\\path.txt",
        ];
        for pattern in patterns {
            let compiled = Glob::new(pattern);
            for path in paths {
                assert_eq!(
                    matches(pattern, path),
                    compiled.is_match(path),
                    "{pattern} against {path}"
                );
            }
        }
    }
}
