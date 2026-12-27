//! One set of styles for the whole TUI. Built on the 16 ANSI colours so it follows
//! the terminal's own theme (light or dark). Meaning never relies on colour alone:
//! every status also has a glyph or a word.

use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{Block, BorderType, Borders};

pub const ACCENT: Color = Color::Cyan;
pub const OK: Color = Color::Green;
pub const WARN: Color = Color::Yellow;
pub const ERROR: Color = Color::Red;
pub const MUTED: Color = Color::DarkGray;
/// Running session: the one thing on screen that is live.
pub const LIVE: Color = Color::Magenta;

pub fn text() -> Style {
    Style::default()
}

pub fn bold() -> Style {
    Style::default().add_modifier(Modifier::BOLD)
}

pub fn muted() -> Style {
    Style::default().fg(MUTED)
}

pub fn accent() -> Style {
    Style::default().fg(ACCENT)
}

pub fn accent_bold() -> Style {
    accent().add_modifier(Modifier::BOLD)
}

pub fn ok() -> Style {
    Style::default().fg(OK)
}

pub fn warn() -> Style {
    Style::default().fg(WARN)
}

pub fn error() -> Style {
    Style::default().fg(ERROR)
}

pub fn live() -> Style {
    Style::default().fg(LIVE).add_modifier(Modifier::BOLD)
}

/// Ticket keys (ABC-123): bold so the eye finds them in a list.
pub fn key() -> Style {
    Style::default()
        .fg(Color::Blue)
        .add_modifier(Modifier::BOLD)
}

/// Durations: always the same colour so totals are easy to scan.
pub fn duration() -> Style {
    Style::default().fg(WARN)
}

/// Highlighted row in a list.
pub fn selected() -> Style {
    Style::default()
        .bg(Color::Blue)
        .fg(Color::White)
        .add_modifier(Modifier::BOLD)
}

/// A key in a hint ("[ s ] start").
pub fn key_chip() -> Style {
    Style::default()
        .bg(Color::DarkGray)
        .fg(Color::White)
        .add_modifier(Modifier::BOLD)
}

/// The active tab in the header.
pub fn tab_active() -> Style {
    Style::default()
        .bg(ACCENT)
        .fg(Color::Black)
        .add_modifier(Modifier::BOLD)
}

pub fn tab_inactive() -> Style {
    Style::default().fg(Color::Gray)
}

/// The "klock" badge in the header.
pub fn badge() -> Style {
    Style::default()
        .bg(Color::Green)
        .fg(Color::Black)
        .add_modifier(Modifier::BOLD)
}

/// A rounded panel. Focused panels get the accent border, others a muted one.
pub fn panel(title: &str, focused: bool) -> Block<'static> {
    let border = if focused { accent() } else { muted() };
    let title_style = if focused { accent_bold() } else { bold() };
    let mut block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(border);
    if !title.is_empty() {
        block = block.title(ratatui::text::Span::styled(
            format!(" {title} "),
            title_style,
        ));
    }
    block
}

/// A dialog frame: rounded, accent border, title in bold.
pub fn dialog(title: &str, tone: Tone) -> Block<'static> {
    let colour = match tone {
        Tone::Normal => ACCENT,
        Tone::Danger => ERROR,
        Tone::Warning => WARN,
    };
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(colour))
        .title(ratatui::text::Span::styled(
            format!(" {title} "),
            Style::default().fg(colour).add_modifier(Modifier::BOLD),
        ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Normal,
    Warning,
    Danger,
}
