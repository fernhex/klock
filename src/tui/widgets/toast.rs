use std::time::{Duration, Instant};

use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Padding, Paragraph};
use ratatui::Frame;
use unicode_width::UnicodeWidthStr;

use crate::tui::theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Warn,
    Error,
}

impl ToastKind {
    fn color(self) -> Color {
        match self {
            ToastKind::Info => theme::ACCENT,
            ToastKind::Success => theme::OK,
            ToastKind::Warn => theme::WARN,
            ToastKind::Error => theme::ERROR,
        }
    }

    fn glyph(self) -> &'static str {
        match self {
            ToastKind::Info => "i",
            ToastKind::Success => "✓",
            ToastKind::Warn => "!",
            ToastKind::Error => "✗",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub message: String,
    pub kind: ToastKind,
    pub expires_at: Instant,
}

impl Toast {
    pub fn new(message: impl Into<String>, kind: ToastKind, ttl: Duration) -> Self {
        Self {
            message: message.into(),
            kind,
            expires_at: Instant::now() + ttl,
        }
    }

    pub fn info(message: impl Into<String>) -> Self {
        Self::new(message, ToastKind::Info, Duration::from_secs(3))
    }

    pub fn success(message: impl Into<String>) -> Self {
        Self::new(message, ToastKind::Success, Duration::from_secs(3))
    }

    pub fn warn(message: impl Into<String>) -> Self {
        Self::new(message, ToastKind::Warn, Duration::from_secs(5))
    }

    pub fn error(message: impl Into<String>) -> Self {
        Self::new(message, ToastKind::Error, Duration::from_secs(8))
    }

    pub fn is_expired(&self) -> bool {
        Instant::now() >= self.expires_at
    }
}

const MAX_WIDTH: u16 = 60;
const MAX_LINES: usize = 4;

/// Bottom-right, just above the status bar. Long messages wrap (up to 4 lines).
pub fn draw(frame: &mut Frame, toast: &Toast, area: Rect) {
    let max_text = MAX_WIDTH.min(area.width.saturating_sub(6)) as usize;
    if max_text < 10 || area.height < 6 {
        return;
    }
    let mut lines = wrap(&toast.message, max_text.saturating_sub(2));
    if lines.len() > MAX_LINES {
        lines.truncate(MAX_LINES);
        if let Some(last) = lines.last_mut() {
            *last = crate::tui::fmt::truncate(&format!("{last}…"), max_text - 2);
        }
    }
    let text_w = lines.iter().map(|l| l.width()).max().unwrap_or(0) + 2;
    let width = text_w as u16 + 4;
    let height = lines.len() as u16 + 2;
    let rect = Rect {
        x: area.x + area.width.saturating_sub(width + 1),
        y: area.y + area.height.saturating_sub(height + 1),
        width,
        height,
    };
    let colour = toast.kind.color();
    let text: Vec<Line> = lines
        .into_iter()
        .enumerate()
        .map(|(i, l)| {
            let lead = if i == 0 {
                Span::styled(
                    format!("{} ", toast.kind.glyph()),
                    Style::default().fg(colour),
                )
            } else {
                Span::raw("  ")
            };
            Line::from(vec![lead, Span::raw(l)])
        })
        .collect();
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(colour))
        .padding(Padding::horizontal(1));
    frame.render_widget(Clear, rect);
    frame.render_widget(Paragraph::new(text).block(block), rect);
}

/// Word wrap to `width` columns. Words longer than a line are cut.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines = Vec::new();
    for para in text.lines() {
        let mut line = String::new();
        for word in para.split_whitespace() {
            let word = if word.width() > width {
                crate::tui::fmt::truncate(word, width)
            } else {
                word.to_string()
            };
            if line.is_empty() {
                line = word;
            } else if line.width() + 1 + word.width() <= width {
                line.push(' ');
                line.push_str(&word);
            } else {
                lines.push(std::mem::take(&mut line));
                line = word;
            }
        }
        lines.push(line);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::wrap;

    #[test]
    fn wrap_breaks_on_words() {
        assert_eq!(
            wrap("the quick brown fox jumps", 10),
            vec!["the quick", "brown fox", "jumps"]
        );
        assert_eq!(wrap("short", 10), vec!["short"]);
        assert_eq!(wrap("a\nb", 10), vec!["a", "b"]);
    }
}
