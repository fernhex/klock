//! Shared pieces for dialogs: a fixed-size centred frame and a key-hint footer.

use ratatui::layout::{Alignment, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Padding, Paragraph};
use ratatui::Frame;

use crate::tui::theme::{self, Tone};

/// A `width` × `height` rect centred in `screen`, shrunk to fit with a 1-cell margin.
pub fn centered(width: u16, height: u16, screen: Rect) -> Rect {
    let w = width.min(screen.width.saturating_sub(2)).max(1);
    let h = height.min(screen.height.saturating_sub(2)).max(1);
    Rect {
        x: screen.x + (screen.width.saturating_sub(w)) / 2,
        y: screen.y + (screen.height.saturating_sub(h)) / 2,
        width: w,
        height: h,
    }
}

/// Clears a centred rect, draws the dialog frame and returns the area inside it
/// (with one column of padding on each side).
pub fn open(frame: &mut Frame, screen: Rect, title: &str, tone: Tone, w: u16, h: u16) -> Rect {
    let rect = centered(w, h, screen);
    let block = theme::dialog(title, tone).padding(Padding::horizontal(1));
    let inner = block.inner(rect);
    frame.render_widget(Clear, rect);
    frame.render_widget(block, rect);
    inner
}

/// Key chips followed by their labels: " Enter  save   Esc  cancel".
pub fn hint_spans<'a>(hints: &[(&'a str, &'a str)]) -> Vec<Span<'a>> {
    let mut spans = Vec::with_capacity(hints.len() * 3);
    for (i, (key, label)) in hints.iter().enumerate() {
        if i > 0 {
            spans.push(Span::raw("  "));
        }
        spans.push(Span::styled(format!(" {key} "), theme::key_chip()));
        spans.push(Span::styled(format!(" {label}"), theme::muted()));
    }
    spans
}

/// Width in columns of `hint_spans(hints)`.
pub fn hints_width(hints: &[(&str, &str)]) -> usize {
    Line::from(hint_spans(hints)).width()
}

/// Draws key hints on the last row of `inner`, centred.
pub fn footer(frame: &mut Frame, inner: Rect, hints: &[(&str, &str)]) {
    if inner.height == 0 {
        return;
    }
    let row = Rect {
        y: inner.y + inner.height - 1,
        height: 1,
        ..inner
    };
    frame.render_widget(
        Paragraph::new(Line::from(hint_spans(hints))).alignment(Alignment::Center),
        row,
    );
}
