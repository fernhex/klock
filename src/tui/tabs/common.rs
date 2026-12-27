//! Pieces the Today and Pending tabs share: entry status, audit notes, timeline slots.

use chrono::{Local, NaiveDate};
use ratatui::layout::{Alignment, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};
use ratatui::Frame;

use crate::config::models::{PendingEntry, Session};
use crate::services::audit::{span, Note};
use crate::tui::fmt::{minutes_of_day, session_start, short_minutes};
use crate::tui::theme;
use crate::tui::widgets::timeline::{Kind, Slot};
use crate::utils::time::{format_minutes, minutes_to_hhmm, MINUTES_PER_DAY};

/// Glyph + word for an entry's push state. Fully pushed entries leave the queue, so a
/// pending entry is either waiting or pushed to some of its clocks.
pub fn status(entry: &PendingEntry) -> (Span<'static>, Kind) {
    let pushed = entry.pushed_clock_ids.len();
    let total = entry.clock_ids.len();
    if pushed == 0 {
        (Span::styled("○", theme::accent()), Kind::Queued)
    } else if pushed < total {
        (Span::styled("◐", theme::warn()), Kind::Partial)
    } else {
        (Span::styled("●", theme::ok()), Kind::Pushed)
    }
}

pub fn task_key(entry: &PendingEntry) -> &str {
    entry.task_key.as_deref().unwrap_or(&entry.task_id)
}

/// The entry as a timeline slot, if it has valid times.
pub fn slot(entry: &PendingEntry) -> Option<Slot> {
    let (start, end) = span(entry)?;
    Some(Slot {
        start,
        end,
        kind: status(entry).1,
    })
}

/// The running session as a slot on `date`, growing until now.
pub fn session_slot(session: &Session, date: NaiveDate) -> Option<Slot> {
    if session.active_date != date {
        return None;
    }
    let start = minutes_of_day(session_start(session));
    let mut end = minutes_of_day(Local::now());
    if end < start {
        end += MINUTES_PER_DAY;
    }
    Some(Slot {
        start,
        end: end.max(start + 1),
        kind: Kind::Running,
    })
}

/// Minutes since midnight now, if `date` is today (for the timeline marker).
pub fn now_on(date: NaiveDate) -> Option<u32> {
    (Local::now().date_naive() == date).then(|| minutes_of_day(Local::now()))
}

/// One audit note as a styled line. Warnings get "!", gaps a dim "·".
pub fn note_line(note: &Note, indent: &'static str) -> Line<'static> {
    let (glyph, style, text) = match note {
        Note::Overlap {
            first,
            second,
            from,
            to,
        } => (
            "!",
            theme::warn(),
            format!(
                "#{second} overlaps #{first} by {} ({}-{})",
                short_minutes(to - from),
                clock(*from),
                clock(*to)
            ),
        ),
        Note::Gap { from, to } => (
            "·",
            theme::muted(),
            format!(
                "gap {}-{} ({})",
                clock(*from),
                clock(*to),
                format_minutes(to - from)
            ),
        ),
        Note::MissingTimes { idx } => (
            "!",
            theme::warn(),
            format!("#{idx} has no start or end: select it and press e"),
        ),
    };
    let text_style = if note.is_warning() {
        theme::text()
    } else {
        theme::muted()
    };
    Line::from(vec![
        Span::raw(indent),
        Span::styled(glyph, style),
        Span::raw(" "),
        Span::styled(text, text_style),
    ])
}

fn clock(minutes: u32) -> String {
    let m = minutes_to_hhmm(minutes % MINUTES_PER_DAY);
    let hhmm = format!("{}:{}", &m[..2], &m[2..]);
    if minutes >= MINUTES_PER_DAY {
        format!("{hhmm}+1")
    } else {
        hhmm
    }
}

/// A centred empty state: a title and a hint, vertically centred in `area`.
pub fn empty_state(frame: &mut Frame, area: Rect, title: &str, hint: Line<'static>) {
    let top = area.height.saturating_sub(3) / 2;
    let rect = Rect {
        y: area.y + top,
        height: area.height.saturating_sub(top),
        ..area
    };
    frame.render_widget(
        Paragraph::new(vec![
            Line::styled(title.to_string(), theme::bold()),
            Line::raw(""),
            hint,
        ])
        .alignment(Alignment::Center)
        .wrap(Wrap { trim: true }),
        rect,
    );
}

/// "press [s] to start": a hint line with key chips inline.
pub fn key_hint(parts: &[(&'static str, &'static str)]) -> Line<'static> {
    let mut spans = Vec::new();
    for (i, (key, label)) in parts.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled("   ", theme::muted()));
        }
        spans.push(Span::styled(format!(" {key} "), theme::key_chip()));
        spans.push(Span::styled(format!(" {label}"), theme::muted()));
    }
    Line::from(spans)
}
