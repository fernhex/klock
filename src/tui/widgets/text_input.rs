use crossterm::event::{Event as CtEvent, KeyEvent};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use tui_input::backend::crossterm::EventHandler;
use tui_input::Input;

use crate::tui::theme;

pub fn handle_key(input: &mut Input, key: KeyEvent) -> bool {
    input.handle_event(&CtEvent::Key(key)).is_some()
}

/// How a text field is shown.
#[derive(Debug, Clone, Copy, Default)]
pub struct FieldOpts<'a> {
    pub focused: bool,
    /// Show "•" instead of the characters (API tokens).
    pub masked: bool,
    /// Dim text shown while the field is empty.
    pub placeholder: &'a str,
}

/// A search-style input inside a rounded box (3 rows).
pub fn draw_box(frame: &mut Frame, area: Rect, input: &Input, title: &str, opts: FieldOpts) {
    let block = theme::panel(title, opts.focused);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    draw_value(frame, inner, input, opts);
}

/// One form row: `label` in a fixed-width column, then the value, underlined so it
/// reads as a field in any terminal theme. The focused row gets a "›" marker.
pub fn draw_field(
    frame: &mut Frame,
    area: Rect,
    label: &str,
    label_width: u16,
    input: &Input,
    opts: FieldOpts,
) {
    if area.width <= label_width + 3 || area.height == 0 {
        return;
    }
    let (marker, label_style) = if opts.focused {
        ("› ", theme::accent_bold())
    } else {
        ("  ", theme::muted())
    };
    let label_text = crate::tui::fmt::fit(label, label_width as usize);
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(marker, theme::accent_bold()),
            Span::styled(label_text, label_style),
        ])),
        Rect {
            width: label_width + 2,
            height: 1,
            ..area
        },
    );
    let value_area = Rect {
        x: area.x + label_width + 3,
        width: area.width - label_width - 3,
        height: 1,
        ..area
    };
    // The underline marks the whole field width, not just the typed text.
    let underline = Style::default().add_modifier(Modifier::UNDERLINED);
    let base = if opts.focused {
        underline.fg(theme::ACCENT)
    } else {
        underline.fg(theme::MUTED)
    };
    frame.render_widget(
        Paragraph::new(" ".repeat(value_area.width as usize)).style(base),
        value_area,
    );
    draw_value(frame, value_area, input, opts);
}

fn draw_value(frame: &mut Frame, area: Rect, input: &Input, opts: FieldOpts) {
    let width = area.width.max(1) as usize;
    let scroll = input.visual_scroll(width);
    // Drawing patches the cells' style, so the underline from `draw_field` stays.
    if input.value().is_empty() && !opts.placeholder.is_empty() {
        frame.render_widget(
            Paragraph::new(Span::styled(
                opts.placeholder.to_string(),
                theme::muted().add_modifier(Modifier::ITALIC),
            )),
            area,
        );
    } else {
        let display: String = if opts.masked {
            "•".repeat(input.value().chars().count())
        } else {
            input.value().to_string()
        };
        frame.render_widget(Paragraph::new(display).scroll((0, scroll as u16)), area);
    }
    if opts.focused {
        let cursor_col = input.visual_cursor().saturating_sub(scroll);
        frame.set_cursor_position((area.x + cursor_col as u16, area.y));
    }
}
