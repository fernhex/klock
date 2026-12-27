//! The day at a glance: the running session, a timeline, the queued entries with their
//! audit notes, and the time each clock already has.

use chrono::Local;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};
use ratatui::Frame;

use super::common::{
    empty_state, key_hint, note_line, now_on, session_slot, slot, span_label, status, task_key,
};
use crate::services::audit::{audit, clocks_of, entry_minutes, entry_minutes_of, unpushed_minutes};
use crate::tui::app::App;
use crate::tui::fmt::{
    colon_time, count, day_label, fit, hms, relative_day, session_start, short_minutes, truncate,
};
use crate::tui::theme;
use crate::tui::widgets::timeline;

pub fn draw(frame: &mut Frame, app: &mut App, area: Rect) {
    // The legend is the first thing to go on a short terminal.
    let timeline_h = if area.height >= 19 { 6 } else { 5 };
    let [card, bar, rest] = Layout::vertical([
        Constraint::Length(4),
        Constraint::Length(timeline_h),
        Constraint::Min(0),
    ])
    .areas(area);
    let [entries, clocks] =
        Layout::horizontal([Constraint::Percentage(60), Constraint::Percentage(40)]).areas(rest);

    draw_session(frame, app, card);
    draw_timeline(frame, app, bar);
    draw_entries(frame, app, entries);
    draw_clocks(frame, app, clocks);
}

fn draw_session(frame: &mut Frame, app: &App, area: Rect) {
    let block = theme::panel("Session", app.session.is_some());
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let lines = match &app.session {
        None => vec![
            Line::styled(" Nothing running", theme::bold()),
            key_hint(&[("s", "start a ticket"), ("c", "continue the last one")]),
        ],
        Some(s) => {
            let start = session_start(s);
            let mut meta = vec![
                Span::raw("   "),
                Span::styled(hms(Local::now() - start), theme::live()),
                Span::styled(
                    format!(
                        "  since {} · {} · logs to {}",
                        start.format("%H:%M"),
                        s.project_code,
                        day_label(s.active_date)
                    ),
                    theme::muted(),
                ),
            ];
            if let Some(end) = s.end_time_override.as_deref().filter(|e| !e.is_empty()) {
                meta.push(Span::styled(
                    format!(" · planned end {}", colon_time(end)),
                    theme::muted(),
                ));
            }
            vec![
                Line::from(vec![
                    Span::styled(" ● ", theme::live()),
                    Span::styled(
                        s.task_key.clone().unwrap_or_else(|| s.task_id.clone()),
                        theme::key(),
                    ),
                    Span::raw(format!("  {}", s.task_title)),
                ]),
                Line::from(meta),
            ]
        }
    };
    frame.render_widget(Paragraph::new(lines), inner);
}

fn draw_timeline(frame: &mut Frame, app: &App, area: Rect) {
    let date = app.active_date;
    let relative = relative_day(date, Local::now().date_naive());
    let title = if relative.is_empty() {
        day_label(date)
    } else {
        format!("{} · {relative}", day_label(date))
    };
    let block = theme::panel(&title, false);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let slots: Vec<_> = app
        .pending
        .entries
        .iter()
        .filter(|e| e.date == date)
        .filter_map(slot)
        .chain(app.session.as_ref().and_then(|s| session_slot(s, date)))
        .collect();
    let bar = Rect {
        x: inner.x + 1,
        width: inner.width.saturating_sub(2),
        height: inner.height.min(3),
        ..inner
    };
    timeline::draw(frame, bar, &slots, now_on(date));
    if inner.height >= 4 {
        let row = Rect {
            y: inner.y + 3,
            height: 1,
            ..bar
        };
        frame.render_widget(Paragraph::new(timeline::legend()), row);
    }
}

fn draw_entries(frame: &mut Frame, app: &App, area: Rect) {
    let days = audit(&app.pending.entries, Some(app.active_date));
    let Some(day) = days.first() else {
        let block = theme::panel("Queued", false);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        empty_state(
            frame,
            inner,
            "Nothing queued for this day",
            Line::styled("Stopping a session queues an entry here.", theme::muted()),
        );
        return;
    };
    let title = format!(
        "{} queued · {}",
        count(day.entries.len(), "entry", "entries"),
        short_minutes(day.total_minutes)
    );
    let block = theme::panel(&title, false);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let mut lines: Vec<Line> = day
        .entries
        .iter()
        .map(|e| {
            Line::from(vec![
                Span::raw(" "),
                status(e).0,
                Span::styled(format!(" #{:<3} ", e.idx), theme::muted()),
                Span::raw(fit(&span_label(e), 14)),
                Span::styled(
                    format!("{:>7} ", short_minutes(entry_minutes(e))),
                    theme::duration(),
                ),
                Span::styled(format!("{} ", task_key(e)), theme::key()),
                Span::raw(e.task_title.clone()),
            ])
        })
        .collect();
    // Warnings first: they are what needs fixing before a push.
    let (warnings, gaps): (Vec<_>, Vec<_>) = day.notes.iter().partition(|n| n.is_warning());
    lines.extend(warnings.into_iter().chain(gaps).map(|n| note_line(n, " ")));

    let room = inner.height as usize;
    if lines.len() > room && room > 0 {
        let hidden = lines.len() - (room - 1);
        lines.truncate(room - 1);
        lines.push(Line::styled(
            format!(" … {hidden} more, see Pending (2)"),
            theme::muted(),
        ));
    }
    frame.render_widget(Paragraph::new(lines), inner);
}

fn draw_clocks(frame: &mut Frame, app: &App, area: Rect) {
    let title = if app.today.loading() {
        format!("Clocks {}", app.spinner.glyph())
    } else {
        match app
            .today
            .last_summary_fetch
            .map(|t| t.elapsed().as_secs() / 60)
        {
            Some(0) | None => "Clocks".to_string(),
            Some(m) => format!("Clocks · {} ago", short_minutes(m as u32)),
        }
    };
    let block = theme::panel(&title, false);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let days = audit(&app.pending.entries, Some(app.active_date));
    let entries = days.first().map(|d| d.entries.as_slice()).unwrap_or(&[]);
    let rows = &app.today.summary_rows;
    let mut clock_ids: Vec<String> = rows.iter().map(|r| r.clock_id.clone()).collect();
    for id in clocks_of(entries) {
        if !clock_ids.contains(&id) {
            clock_ids.push(id);
        }
    }

    if clock_ids.is_empty() {
        let text = if app.today.loading() {
            "Loading…"
        } else {
            "No clocks linked. Link one on the Projects tab (3)."
        };
        frame.render_widget(
            Paragraph::new(Line::styled(text, theme::muted())).wrap(Wrap { trim: true }),
            inner,
        );
        return;
    }

    // One block per clock and no grand total: clocks can mirror each other.
    let width = inner.width as usize;
    let mut lines = Vec::new();
    for id in clock_ids {
        lines.push(Line::styled(
            format!(" {}", truncate(&id, width.saturating_sub(1))),
            theme::bold(),
        ));
        let mut spans = vec![Span::raw("  ")];
        match rows.iter().find(|r| r.clock_id == id).map(|r| &r.hours) {
            Some(Ok(h)) => {
                spans.push(Span::styled(
                    short_minutes(entry_minutes_of(*h)),
                    theme::duration(),
                ));
                spans.push(Span::styled(" logged", theme::muted()));
            }
            Some(Err(e)) => {
                spans.push(Span::styled(format!("✗ {e}"), theme::error()));
                lines.push(Line::from(std::mem::replace(
                    &mut spans,
                    vec![Span::raw("  ")],
                )));
            }
            None if app.today.loading() => spans.push(Span::styled("loading…", theme::muted())),
            None => spans.push(Span::styled("not linked", theme::muted())),
        }
        let waiting = unpushed_minutes(entries, &id);
        if waiting > 0 {
            let sep = if spans.len() > 1 { " · " } else { "" };
            spans.push(Span::styled(
                format!("{sep}+{} queued", short_minutes(waiting)),
                theme::accent(),
            ));
        }
        if spans.len() > 1 {
            lines.push(Line::from(spans));
        }
    }
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
}
