#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Color {
    #[default]
    Default,
    Red,
    Green,
    Yellow,
    Magenta,
    Cyan,
    DarkGray,
    /// The mark's solid phases, and an error: Crucible's ember.
    Ember,
    /// The mark's open phases: Crucible's flame.
    Flame,
}

impl Color {
    fn sgr(self) -> &'static str {
        match self {
            Self::Default => "39",
            Self::Red => "31",
            Self::Green => "32",
            Self::Yellow => "33",
            Self::Magenta => "35",
            Self::Cyan => "36",
            Self::DarkGray => "90",
            Self::Ember => "38;5;202",
            Self::Flame => "38;5;214",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Style {
    pub fg: Color,
    pub bold: bool,
    pub dim: bool,
}

impl Style {
    pub fn fg(color: Color) -> Self {
        Self {
            fg: color,
            ..Self::default()
        }
    }

    pub fn bold() -> Self {
        Self {
            bold: true,
            ..Self::default()
        }
    }

    pub fn dim() -> Self {
        Self {
            dim: true,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cell {
    ch: char,
    style: Style,
}

impl Default for Cell {
    fn default() -> Self {
        Self {
            ch: ' ',
            style: Style::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screen {
    width: usize,
    height: usize,
    cells: Vec<Cell>,
}

impl Screen {
    pub fn new(width: usize, height: usize) -> Self {
        let width = width.max(1);
        let height = height.max(1);

        Self {
            width,
            height,
            cells: vec![Cell::default(); width * height],
        }
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    /// Write one line at `y`, starting at `x`. Characters past the right edge
    /// are dropped, not wrapped: a terminal frame never reflows.
    pub fn put(&mut self, x: usize, y: usize, text: &str, style: Style) {
        if y >= self.height {
            return;
        }

        for (column, ch) in (x..).zip(text.chars()) {
            if column >= self.width {
                break;
            }

            self.cells[y * self.width + column] = Cell { ch, style };
        }
    }

    pub fn render_row(&self, y: usize, color: bool) -> String {
        if y >= self.height {
            return String::new();
        }

        let mut out = String::new();

        if color {
            out.push_str("\x1b[0m");
        }

        let mut current = Style::default();

        for cell in &self.cells[y * self.width..(y + 1) * self.width] {
            if color && cell.style != current {
                out.push_str(&style_sequence(cell.style));
                current = cell.style;
            }
            out.push(cell.ch);
        }

        if color {
            out.push_str("\x1b[0m");
        }

        out
    }
}

/// One row being built: styled runs of text, and its width in columns.
#[derive(Debug, Clone, Default)]
pub struct Line {
    runs: Vec<(String, Style)>,
    width: usize,
}

impl Line {
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends `text` in `style`.
    pub fn add(&mut self, text: &str, style: Style) -> &mut Self {
        self.width += text.chars().count();
        self.runs.push((text.to_owned(), style));
        self
    }

    /// Appends `count` spaces.
    pub fn pad(&mut self, count: usize) -> &mut Self {
        self.add(&" ".repeat(count), Style::default())
    }

    pub fn width(&self) -> usize {
        self.width
    }

    /// Writes the row into `screen` at row `y`, clipped at its right edge.
    pub fn draw(&self, screen: &mut Screen, y: usize) {
        let mut x = 0;
        for (text, style) in &self.runs {
            screen.put(x, y, text, *style);
            x += text.chars().count();
        }
    }
}

/// `text` cut to `width` columns, an ellipsis marking the cut.
pub fn truncate(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        return text.to_owned();
    }
    if width == 0 {
        return String::new();
    }
    let mut cut: String = text.chars().take(width - 1).collect();
    cut.push('…');
    cut
}

fn style_sequence(style: Style) -> String {
    let mut codes = vec!["0".to_string(), style.fg.sgr().to_string()];

    if style.bold {
        codes.push("1".to_string());
    }
    if style.dim {
        codes.push("2".to_string());
    }

    format!("\x1b[{}m", codes.join(";"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_truncated_at_the_right_edge() {
        let mut screen = Screen::new(5, 1);
        screen.put(0, 0, "abcdef", Style::default());

        assert_eq!("abcde", screen.render_row(0, false));
    }

    #[test]
    fn a_row_is_padded_to_the_screen_width() {
        let mut screen = Screen::new(6, 1);
        screen.put(0, 0, "ok", Style::default());

        assert_eq!("ok    ", screen.render_row(0, false));
    }

    #[test]
    fn colour_is_emitted_only_when_asked_for() {
        let mut screen = Screen::new(4, 1);
        screen.put(0, 0, "pass", Style::fg(Color::Green));

        assert_eq!("pass", screen.render_row(0, false));
        assert_eq!("\x1b[0m\x1b[0;32mpass\x1b[0m", screen.render_row(0, true));
    }

    #[test]
    fn a_hidden_row_is_empty() {
        let screen = Screen::new(4, 1);
        assert_eq!("", screen.render_row(1, false));
    }
}
