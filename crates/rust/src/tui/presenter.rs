use super::screen::Screen;

/// Draws a frame in the normal scroll flow. The cursor ends on the frame's
/// last row, so the next frame moves up by the previous height before drawing.
/// This keeps the region anchored without an alternate screen.
#[derive(Debug, Default)]
pub struct InlinePresenter {
    last_height: usize,
}

impl InlinePresenter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn present(&mut self, screen: &Screen, color: bool) -> String {
        let mut out = String::new();

        if self.last_height > 0 {
            let up = self.last_height.saturating_sub(1);
            if up > 0 {
                out.push_str(&format!("\x1b[{up}A"));
            }
            out.push('\r');

            if screen.height() < self.last_height {
                out.push_str("\x1b[J");
            }
        }

        for y in 0..screen.height() {
            if y > 0 {
                out.push_str("\r\n");
            }

            out.push_str("\x1b[2K");
            out.push_str(&screen.render_row(y, color));
        }

        self.last_height = screen.height();
        out
    }

    /// Leave the cursor on a fresh line after the region.
    pub fn finish(&mut self) -> String {
        if self.last_height == 0 {
            return String::new();
        }

        self.last_height = 0;
        "\r\n".to_string()
    }
}

/// Owns the alternate screen. Every frame starts at home, so a shorter frame
/// cannot leave the previous frame's rows behind.
#[derive(Debug, Default)]
pub struct FullscreenPresenter;

impl FullscreenPresenter {
    pub fn new() -> Self {
        Self
    }

    pub fn begin(&self) -> &'static str {
        "\x1b[?1049h\x1b[?25l\x1b[2J\x1b[H"
    }

    pub fn present(&self, screen: &Screen, color: bool) -> String {
        let mut out = String::from("\x1b[H");

        for y in 0..screen.height() {
            out.push_str("\x1b[2K");
            out.push_str(&screen.render_row(y, color));

            if y + 1 < screen.height() {
                out.push_str("\r\n");
            }
        }

        out.push_str("\x1b[J");
        out
    }

    pub fn finish(&self) -> &'static str {
        "\x1b[?25h\x1b[?1049l"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::screen::Style;

    fn screen() -> Screen {
        let mut screen = Screen::new(4, 2);
        screen.put(0, 0, "one", Style::default());
        screen.put(0, 1, "two", Style::default());
        screen
    }

    #[test]
    fn the_first_frame_does_not_move_up() {
        let mut presenter = InlinePresenter::new();
        let out = presenter.present(&screen(), false);

        assert!(!out.contains("\x1b[1A"));
        assert!(out.contains("\x1b[2Kone"));
        assert!(out.contains("\r\n\x1b[2Ktwo"));
    }

    #[test]
    fn the_next_frame_moves_up_from_the_last_row() {
        let mut presenter = InlinePresenter::new();
        let _ = presenter.present(&screen(), false);
        let out = presenter.present(&screen(), false);

        assert!(out.starts_with("\x1b[1A\r"));
    }

    #[test]
    fn a_shorter_frame_erases_the_rows_below_it() {
        let mut presenter = InlinePresenter::new();
        let _ = presenter.present(&screen(), false);
        let short = Screen::new(4, 1);
        let out = presenter.present(&short, false);

        assert!(out.contains("\x1b[J"));
    }

    #[test]
    fn finishing_moves_to_a_fresh_line() {
        let mut presenter = InlinePresenter::new();
        let _ = presenter.present(&screen(), false);

        assert_eq!("\r\n", presenter.finish());
        assert_eq!("", presenter.finish());
    }

    #[test]
    fn the_fullscreen_presenter_homes_every_frame() {
        let presenter = FullscreenPresenter::new();
        let out = presenter.present(&screen(), false);

        assert!(presenter.begin().contains("\x1b[?1049h"));
        assert!(out.starts_with("\x1b[H"));
        assert!(out.contains("\x1b[2Kone"));
        assert!(out.contains("\r\n\x1b[2Ktwo"));
        assert!(out.ends_with("\x1b[J"));
        assert!(presenter.finish().contains("\x1b[?1049l"));
    }
}
