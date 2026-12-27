use chrono::Local;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use crate::tui::app::App;
use crate::tui::fmt::{day_label, hms, session_start};
use crate::tui::keymap;
use crate::tui::state::Tab;
use crate::tui::widgets::{dialog, overlay, toast};
use crate::tui::{tabs, theme};

pub const MIN_WIDTH: u16 = 60;
pub const MIN_HEIGHT: u16 = 16;

pub fn draw(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        draw_too_small(frame, area);
        return;
    }
    let [header, body, status] = Layout::vertical([
        Constraint::Length(2),
        Constraint::Min(0),
        Constraint::Length(1),
    ])
    .areas(area);

    draw_header(frame, app, header);
    tabs::draw_active(frame, app, body);
    draw_status_bar(frame, app, status);
    overlay::draw(frame, app, area);
    if let Some(t) = app.toast.as_ref().filter(|t| !t.is_expired()) {
        toast::draw(frame, t, area);
    }
}

fn draw_too_small(frame: &mut Frame, area: Rect) {
    let lines = vec![
        Line::styled("Terminal too small", theme::bold()),
        Line::styled(
            format!(
                "{}x{}, need {MIN_WIDTH}x{MIN_HEIGHT}",
                area.width, area.height
            ),
            theme::muted(),
        ),
    ];
    frame.render_widget(Paragraph::new(lines).alignment(Alignment::Center), area);
}

fn draw_header(frame: &mut Frame, app: &App, area: Rect) {
    let [top, rule] = Layout::vertical([Constraint::Length(1); 2]).areas(area);
    let mut spans = vec![Span::styled(" klock ", theme::badge()), Span::raw(" ")];
    for tab in Tab::ALL {
        let queued = app.pending.entries.len();
        let title = if tab == Tab::Pending && queued > 0 {
            format!(" {} {queued} ", tab.title())
        } else {
            format!(" {} ", tab.title())
        };
        let style = if tab == app.tab {
            theme::tab_active()
        } else {
            theme::tab_inactive()
        };
        spans.push(Span::styled(title, style));
    }
    let left = Line::from(spans);
    let room = (top.width as usize).saturating_sub(left.width() + 1);
    frame.render_widget(Paragraph::new(left), top);
    frame.render_widget(
        Paragraph::new("─".repeat(rule.width as usize)).style(theme::muted()),
        rule,
    );
    // The most detailed version that fits: ticket, timer and date, down to just the date.
    if let Some(line) = header_right(app).into_iter().find(|l| l.width() <= room) {
        frame.render_widget(Paragraph::new(line).alignment(Alignment::Right), top);
    }
}

fn header_right(app: &App) -> Vec<Line<'static>> {
    // Another day than today is easy to forget, so it stands out.
    let date = if app.active_date == Local::now().date_naive() {
        Span::styled(format!("{} ", day_label(app.active_date)), theme::muted())
    } else {
        Span::styled(format!("! {} ", day_label(app.active_date)), theme::warn())
    };
    let Some(s) = &app.session else {
        return vec![
            Line::from(vec![Span::styled("idle  ", theme::muted()), date.clone()]),
            Line::from(date),
        ];
    };
    let timer = hms(Local::now() - session_start(s));
    let key = s.task_key.as_deref().unwrap_or(&s.task_id);
    vec![
        Line::from(vec![
            Span::styled(format!("● {key} {timer}  "), theme::live()),
            date.clone(),
        ]),
        Line::from(vec![
            Span::styled(format!("● {timer}  "), theme::live()),
            date.clone(),
        ]),
        Line::from(date),
    ]
}

fn draw_status_bar(frame: &mut Frame, app: &App, area: Rect) {
    let busy = app
        .busy_label()
        .map(|l| format!("{} {l} ", app.spinner.glyph()));
    let busy_w = busy.as_ref().map_or(0, |b| Line::raw(b.as_str()).width());
    if let Some(b) = busy {
        frame.render_widget(
            Paragraph::new(Line::styled(b, theme::accent())).alignment(Alignment::Right),
            area,
        );
    }
    // Dialogs carry their own key hints.
    if !app.modals.is_empty() {
        return;
    }
    let room = (area.width as usize).saturating_sub(busy_w + 1);
    let mut hints = keymap::hints(app.tab, app.session.is_some());
    // Help and quit come last and always stay; drop the ones before them if needed.
    while dialog::hints_width(&hints) > room && hints.len() > 2 {
        hints.remove(hints.len() - 3);
    }
    let rect = Rect {
        width: room as u16,
        ..area
    };
    frame.render_widget(Paragraph::new(Line::from(dialog::hint_spans(&hints))), rect);
}
