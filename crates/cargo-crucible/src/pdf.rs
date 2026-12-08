//! A small, deterministic PDF writer for the run report.
//!
//! It uses the built-in Courier font and ASCII/WinAnsi text, so it needs no
//! font files and no PDF crate. The output is one `Report`, not a second
//! document model: the same command, selection, steps and result.

use crate::report::Report;

const PAGE_WIDTH: f64 = 595.0;
const PAGE_HEIGHT: f64 = 842.0;
const MARGIN: f64 = 50.0;
const FONT_SIZE: f64 = 9.0;
const LEADING: f64 = 12.0;
const MAX_CHARS: usize = 92;

pub fn render(report: &Report) -> String {
    let lines = wrap(build_lines(report));
    let pages = paginate(lines);
    let mut objects = Vec::new();

    objects.push("<< /Type /Catalog /Pages 2 0 R >>".to_string());

    let kids = (0..pages.len())
        .map(|index| format!("{} 0 R", 4 + index * 2))
        .collect::<Vec<_>>()
        .join(" ");
    objects.push(format!(
        "<< /Type /Pages /Kids [{}] /Count {} >>",
        kids,
        pages.len()
    ));

    objects.push(
        "<< /Type /Font /Subtype /Type1 /BaseFont /Courier /Encoding /WinAnsiEncoding >>"
            .to_string(),
    );

    for (index, page) in pages.iter().enumerate() {
        let content_number = 4 + index * 2 + 1;
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Resources << /Font << /F1 3 0 R >> >> /Contents {} 0 R >>",
            PAGE_WIDTH as u32, PAGE_HEIGHT as u32, content_number
        ));

        let content = content_stream(page);
        objects.push(format!(
            "<< /Length {} >>\nstream\n{}endstream",
            content.len(),
            content
        ));
    }

    build_pdf(objects)
}

fn build_lines(report: &Report) -> Vec<String> {
    let mut lines = Vec::new();

    lines.push(report.command.clone());
    lines.push(format!("Status: {}", report.status_word()));

    if let Some(selection) = &report.selection {
        lines.push(format!("Selection: {selection}"));
    }

    if let Some(executor) = &report.executor {
        lines.push(format!("Executor: {executor}"));
    }

    if !report.changed.is_empty() {
        lines.push(format!("Changed files: {}", report.changed.join(", ")));
    }

    if !report.related.is_empty() {
        lines.push(format!("Related files: {}", report.related.join(", ")));
    }

    if !report.packages.is_empty() {
        lines.push(format!("Packages: {}", report.packages.join(", ")));
    }

    lines.push(String::new());
    lines.push("Steps".to_string());
    if report.untimed {
        lines.push(format!("{:<24} {:<9} {}", "STEP", "OUTCOME", "EXIT"));
    } else {
        lines.push(format!(
            "{:<24} {:<9} {:<6} {}",
            "STEP", "OUTCOME", "EXIT", "DURATION"
        ));
    }

    for step in &report.steps {
        let exit = step
            .exit_code
            .map(|code| code.to_string())
            .unwrap_or_else(|| "n/a".to_string());

        if report.untimed {
            lines.push(format!(
                "{:<24} {:<9} {}",
                step.name,
                step.outcome.word(),
                exit
            ));
        } else {
            lines.push(format!(
                "{:<24} {:<9} {:<6} {} ms",
                step.name,
                step.outcome.word(),
                exit,
                step.duration_ms,
            ));
        }

        if let Some(detail) = &step.detail {
            for line in detail.lines() {
                lines.push(format!("  {line}"));
            }
        }

        for finding in &step.findings {
            lines.push(format!(
                "  {} {}:{} {}: {}",
                finding.severity, finding.file, finding.line, finding.rule, finding.message
            ));
        }
    }

    lines.push(String::new());
    lines.push(format!("Result: {}", report.summary()));

    lines
}

fn wrap(lines: Vec<String>) -> Vec<String> {
    let mut wrapped = Vec::new();

    for line in lines {
        if line.is_empty() {
            wrapped.push(String::new());
            continue;
        }

        let characters = line.chars().collect::<Vec<_>>();

        // Chunk before escaping: a chunk boundary must never split the `\(`
        // escape into a trailing backslash that escapes the closing `)`.
        for chunk in characters.chunks(MAX_CHARS) {
            let chunk = chunk.iter().collect::<String>();
            wrapped.push(pdf_safe(&chunk));
        }
    }

    wrapped
}

fn paginate(lines: Vec<String>) -> Vec<Vec<String>> {
    let per_page = ((PAGE_HEIGHT - 2.0 * MARGIN) / LEADING).floor().max(1.0) as usize;
    let mut pages = lines
        .chunks(per_page)
        .map(|chunk| chunk.to_vec())
        .collect::<Vec<_>>();

    if pages.is_empty() {
        pages.push(Vec::new());
    }

    pages
}

fn content_stream(lines: &[String]) -> String {
    let mut out = format!("BT\n/F1 {FONT_SIZE} Tf\n{LEADING} TL\n50 792 Td\n");

    for (index, line) in lines.iter().enumerate() {
        if index > 0 {
            out.push_str("T*\n");
        }

        out.push('(');
        out.push_str(line);
        out.push_str(") Tj\n");
    }

    out.push_str("ET\n");
    out
}

fn build_pdf(objects: Vec<String>) -> String {
    let mut pdf = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();

    for (index, body) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.push_str(&format!("{} 0 obj\n{}\nendobj\n", index + 1, body));
    }

    let xref = pdf.len();
    let size = objects.len() + 1;
    pdf.push_str(&format!("xref\n0 {size}\n0000000000 65535 f \n"));

    for offset in offsets {
        pdf.push_str(&format!("{offset:010} 00000 n \n"));
    }

    pdf.push_str(&format!(
        "trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n"
    ));

    pdf
}

fn pdf_safe(text: &str) -> String {
    let mut out = String::new();

    for character in text.chars() {
        match character {
            '\\' | '(' | ')' => {
                out.push('\\');
                out.push(character);
            }
            '\n' | '\r' => out.push(' '),
            '—' | '–' => out.push('-'),
            '“' | '”' => out.push('"'),
            '‘' | '’' => out.push('\''),
            '…' => out.push_str("..."),
            character if character.is_ascii() && !character.is_control() => out.push(character),
            _ => out.push('?'),
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::{Format, Step};

    fn report(steps: Vec<Step>) -> Report {
        let mut report = Report::new("cargo crucible");
        report.steps = steps;
        report
    }

    #[test]
    fn a_pdf_has_a_header_font_and_the_result() {
        let report = report(vec![
            Step::passed("tests", Some(0), 2),
            Step::failed("cpd", Some(1), "a clone", 3),
        ]);
        let pdf = report.render(Format::Pdf);

        assert!(pdf.starts_with("%PDF-1.4\n"));
        assert!(pdf.contains("/BaseFont /Courier"));
        assert!(pdf.contains("(cargo crucible) Tj"));
        assert!(pdf.contains("(Result: status=failed steps=2 failed=1 errored=0 missing=0) Tj"));
        assert!(pdf.ends_with("%%EOF\n"));
        assert!(pdf.contains("\nxref\n"));
    }

    #[test]
    fn a_long_report_gets_more_pages() {
        let steps = (0..150)
            .map(|index| Step::passed(format!("test_{index}"), Some(0), 1))
            .collect::<Vec<_>>();
        let pdf = report(steps).render(Format::Pdf);

        assert!(
            pdf.matches("/Type /Page ").count() >= 2,
            "expected multiple pages"
        );
    }

    #[test]
    fn parentheses_and_backslashes_are_escaped() {
        let report = report(vec![Step::failed("a(b)\\c", Some(1), "detail (x)\\y", 3)]);
        let pdf = report.render(Format::Pdf);

        assert!(pdf.contains("a\\(b\\)\\\\c"));
        assert!(pdf.contains("detail \\(x\\)\\\\y"));
    }
}
