//! XML and report escaping shared by every format: one pass per value.

/// Escapes `&`, `<`, `>` and both quotes for XML text and attributes.
pub(crate) fn xml(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

/// Escapes only what XML text requires: `&`, `<` and `>`.
pub(crate) fn xml_text(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            other => out.push(other),
        }
    }
    out
}

/// An XML attribute's value: the same escaping as XML text.
pub(crate) fn xml_attr(value: &str) -> String {
    xml(value)
}
