//! The queue, grouped by day: a header with the total, the entries, then audit notes.

use chrono::Local;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{List, ListItem, Paragraph, Wrap};
use ratatui::Frame;

use super::common::{empty_state, key_hint, note_line, span_label, status, status_word, task_key};
use crate::config::models::PendingEntry;
use crate::services::audit::{audit, entry_minutes, DayAudit};
use crate::tui::app::App;
use crate::tui::fmt::{count, day_label, day_label_long, fit, relative_day, short_minutes};
use crate::tui::theme;

/// Terminal width from which the selected entry's details get their own pane.
const DETAIL_FROM: u16 = 110;

/// Entry numbers in the order they are shown.
pub fn display_order(entries: &[PendingEntry]) -> Vec<u32> {
    audit(entries, None)
        .iter()
        .flat_map(|d| d.entries.iter().map(|e| e.idx))
        .collect()
}

pub fn draw(frame: &mut Frame, app: &mut App, area: Rect) {
    let selected = app
        .pending
        .entries
        .iter()
        .find(|e| Some(e.idx) == app.pending_ui.selected);
    let (list_area, detail_area) = match selected {
        Some(_) if area.width >= DETAIL_FROM => {
            let [l, d] =
                Layout::horizontal([Constraint::Min(0), Constraint::Length(42)]).areas(area);
            (l, Some(d))
        }
        _ => (area, None),
    };
    if let (Some(e), Some(rect)) = (selected, detail_area) {
        draw_detail(frame, e, rect);
    }

    let days = audit(&app.pending.entries, None);
    let total: u32 = days.iter().map(|d| d.total_minutes).sum();
    let title = if days.is_empty() {
        "Pending".to_string()
    } else {
        format!(
            "Pending · {} · {}",
            count(app.pending.entries.len(), "entry", "entries"),
            short_minutes(total)
        )
    };
    let block = theme::panel(&title, true);
    let inner = block.inner(list_area);
    frame.render_widget(block, list_area);
    if days.is_empty() {
        empty_state(
            frame,
            inner,
            "The queue is empty",
            key_hint(&[("s", "start a ticket")]),
        );
        return;
    }

    let mut items = Vec::new();
    let mut selected_row = None;
    for (i, day) in days.iter().enumerate() {
        if i > 0 {
            items.push(ListItem::new(""));
        }
        items.push(ListItem::new(day_header(day)));
        for e in &day.entries {
            if Some(e.idx) == app.pending_ui.selected {
                selected_row = Some(items.len());
            }
            items.push(ListItem::new(entry_line(e)));
        }
        items.extend(day.notes.iter().map(|n| ListItem::new(note_line(n, "   "))));
    }
    let state = &mut app.pending_ui.list_state;
    state.select(selected_row);
    // Headers can't be selected, so scrolling up would otherwise leave the first one hidden.
    if selected_row.is_some_and(|r| r <= 1) {
        *state.offset_mut() = 0;
    }
    let list = List::new(items)
        .highlight_style(theme::selected())
        .highlight_symbol("▸ ");
    frame.render_stateful_widget(list, inner, state);
}

fn day_header(day: &DayAudit) -> Line<'static> {
    let relative = relative_day(day.date, Local::now().date_naive());
    let mut spans = vec![Span::styled(day_label(day.date), theme::accent_bold())];
    if !relative.is_empty() {
        spans.push(Span::styled(format!(" {relative}"), theme::muted()));
    }
    spans.push(Span::styled(
        format!("  {}", short_minutes(day.total_minutes)),
        theme::duration(),
    ));
    spans.push(Span::styled(
        format!(" in {}", count(day.entries.len(), "entry", "entries")),
        theme::muted(),
    ));
    let warnings = day.notes.iter().filter(|n| n.is_warning()).count();
    if warnings > 0 {
        spans.push(Span::styled(
            format!("  ! {}", count(warnings, "warning", "warnings")),
            theme::warn(),
        ));
    }
    Line::from(spans)
}

fn entry_line(e: &PendingEntry) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("#{:<3} ", e.idx), theme::muted()),
        status(e).0,
        Span::raw(format!(" {} ", fit(&status_word(e), 6))),
        Span::raw(fit(&span_label(e), 14)),
        Span::styled(
            format!("{:>7}  ", short_minutes(entry_minutes(e))),
            theme::duration(),
        ),
        Span::styled(format!("{}  ", task_key(e)), theme::key()),
        Span::raw(e.task_title.clone()),
    ])
}

fn draw_detail(frame: &mut Frame, e: &PendingEntry, area: Rect) {
    let block = theme::panel(&format!("Entry #{}", e.idx), false);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let field = |label: &str, value: String| {
        Line::from(vec![
            Span::styled(fit(label, 10), theme::muted()),
            Span::raw(value),
        ])
    };
    let mut lines = vec![
        Line::styled(task_key(e).to_string(), theme::key()),
        Line::raw(e.task_title.clone()),
        Line::raw(""),
        field("Project", e.project_code.clone()),
        field("Date", day_label_long(e.date)),
        field("Time", span_label(e)),
        field("Duration", short_minutes(entry_minutes(e))),
        Line::raw(""),
        Line::styled("Description", theme::muted()),
        Line::raw(e.description.clone()),
        Line::raw(""),
        Line::styled("Clocks", theme::muted()),
    ];
    for id in &e.clock_ids {
        let (glyph, style, word) = if e.pushed_clock_ids.contains(id) {
            ("●", theme::ok(), "pushed")
        } else {
            ("○", theme::accent(), "queued")
        };
        lines.push(Line::from(vec![
            Span::styled(format!("{glyph} "), style),
            Span::raw(id.clone()),
            Span::styled(format!("  {word}"), theme::muted()),
        ]));
    }
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), inner);
}
