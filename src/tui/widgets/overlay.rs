//! Draws the open dialog. Every dialog uses `dialog::open` (fixed size, shrunk to fit)
//! and ends with a row of key hints.

use chrono::Local;
use ratatui::layout::{Alignment, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{List, ListItem, ListState, Paragraph, Wrap};
use ratatui::Frame;
use tui_input::Input;

use super::dialog;
use super::text_input::{self, FieldOpts};
use super::toast::wrap;
use crate::config::models::{BoardPlatform, ClockPlatform, ProjectConfig, Session};
use crate::services::projects::ClockOption;
use crate::tui::app::App;
use crate::tui::edit;
use crate::tui::fmt::{
    colon_time, day_label, day_label_long, hms, relative_day, session_start, short_minutes,
};
use crate::tui::forms;
use crate::tui::keymap;
use crate::tui::modal::{
    AuthDraft, AuthFieldFocus, Confirm, EditPending, EditPendingFocus, LineKind, MessageLine,
    Modal, SessionDraft, TaskPicker,
};
use crate::tui::theme::{self, Tone};
use crate::tui::widgets::date_picker::DatePickerState;

const WIDTH: u16 = 64;

pub fn draw(frame: &mut Frame, app: &App, screen: Rect) {
    let Some(modal) = app.modals.last() else {
        return;
    };
    match modal {
        Modal::Confirm(c) => draw_confirm(frame, screen, c),
        Modal::Message {
            title,
            tone,
            lines,
            scroll,
        } => draw_message(frame, screen, title, *tone, lines, *scroll),
        Modal::Help => draw_help(frame, screen, app),
        Modal::EditPending(e) => draw_edit_pending(frame, screen, e),
        Modal::AddProjectCode { input, error } => draw_prompt(
            frame,
            screen,
            &Prompt {
                title: "Link a project",
                hint: "A short code of your own. An existing code adds to that project.",
                placeholder: "e.g. ACME",
                error: error.as_deref(),
                verb: "next",
            },
            input,
        ),
        Modal::AddProjectKind { code, state } => draw_pick_list(
            frame,
            screen,
            &format!("Link to {code}"),
            &[
                "Board: where tickets come from".into(),
                "Clock: where time is logged".into(),
            ],
            state,
            "next",
        ),
        Modal::AddProjectPickBoard {
            code,
            options,
            state,
        } => {
            let items: Vec<String> = options
                .iter()
                .map(|b| format!("{}  {}", b.id, b.email))
                .collect();
            draw_pick_list(
                frame,
                screen,
                &format!("Board for {code}"),
                &items,
                state,
                "next",
            );
        }
        Modal::AddProjectPickClock {
            code,
            options,
            state,
        } => {
            let items: Vec<String> = options.iter().map(clock_option_label).collect();
            draw_pick_list(
                frame,
                screen,
                &format!("Clock for {code}"),
                &items,
                state,
                "link",
            );
        }
        Modal::AddProjectSearchQuery { code, input, .. } => draw_prompt(
            frame,
            screen,
            &Prompt {
                title: &format!("Find the project for {code}"),
                hint: "Search the board's projects by name.",
                placeholder: "blank lists all",
                error: None,
                verb: "search",
            },
            input,
        ),
        Modal::AddProjectSearchResults {
            code,
            results,
            state,
            loading,
            ..
        } => {
            let title = format!("Project for {code}");
            if *loading {
                let inner = dialog::open(frame, screen, &title, Tone::Normal, WIDTH, 5);
                draw_searching(frame, row(inner, 0), app);
                dialog::footer(frame, inner, &[("Esc", "cancel")]);
            } else {
                let items: Vec<String> = results
                    .iter()
                    .map(|p| format!("{}  {}", p.key, p.name))
                    .collect();
                draw_pick_list(frame, screen, &title, &items, state, "link");
            }
        }
        Modal::PickIntegrationToRemove {
            code,
            options,
            state,
        } => {
            let items: Vec<String> = options
                .iter()
                .map(|r| format!("{}  {}", r.kind.label(), r.label))
                .collect();
            draw_pick_list(
                frame,
                screen,
                &format!("Unlink from {code}"),
                &items,
                state,
                "unlink",
            );
        }
        Modal::PickProject { state } => {
            let items: Vec<String> = app.config.projects.iter().map(project_label).collect();
            draw_pick_list(
                frame,
                screen,
                "Start: pick a project",
                &items,
                state,
                "next",
            );
        }
        Modal::TaskPicker(p) => draw_task_picker(frame, screen, p, app),
        Modal::StartForm {
            draft,
            start,
            error,
        } => draw_start_form(frame, screen, draft, start, error.as_deref(), app),
        Modal::StopForm { input, error } => {
            if let Some(s) = &app.session {
                draw_stop_form(frame, screen, s, input, error.as_deref());
            }
        }
        Modal::AuthBoardPlatform { state } => draw_pick_list(
            frame,
            screen,
            "Log in to a board",
            &["Jira".into(), "ClickUp".into()],
            state,
            "next",
        ),
        Modal::AuthClockPlatform { state } => draw_pick_list(
            frame,
            screen,
            "Log in to a clock",
            &["Jira worklog".into(), "Clockify".into()],
            state,
            "next",
        ),
        Modal::AuthLoginForm {
            draft,
            focus,
            error,
        } => draw_auth_form(frame, screen, draft, *focus, error.as_deref()),
        Modal::DatePicker {
            state,
            session_running,
        } => draw_date_picker(frame, screen, state, *session_running),
    }
}

/// The `n`th row of `inner`, kept inside it.
fn row(inner: Rect, n: u16) -> Rect {
    rows(inner, n, 1)
}

/// `height` rows of `inner` from the `n`th, cut off above the footer.
fn rows(inner: Rect, n: u16, height: u16) -> Rect {
    let room = inner.height.saturating_sub(1);
    let n = n.min(room);
    Rect {
        y: inner.y + n,
        height: height.min(room - n),
        ..inner
    }
}

fn line(frame: &mut Frame, area: Rect, line: Line) {
    frame.render_widget(Paragraph::new(line), area);
}

fn draw_searching(frame: &mut Frame, area: Rect, app: &App) {
    line(
        frame,
        area,
        Line::from(vec![
            Span::styled(app.spinner.glyph(), theme::accent()),
            Span::raw(" Searching the board…"),
        ]),
    );
}

/// Preview of a form: the result in plain words, or what is wrong with the input.
fn draw_preview(frame: &mut Frame, area: Rect, preview: Result<Line, &str>) {
    let l = match preview {
        Ok(l) => l,
        Err(e) => Line::from(vec![
            Span::styled("✗ ", theme::error()),
            Span::styled(e.to_string(), theme::error()),
        ]),
    };
    frame.render_widget(Paragraph::new(l).wrap(Wrap { trim: true }), area);
}

fn wrapped(lines: &[MessageLine], width: usize) -> Vec<Line<'static>> {
    let mut out = Vec::new();
    for l in lines {
        let (glyph, style) = match l.kind {
            LineKind::Normal => ("", theme::text()),
            LineKind::Muted => ("", theme::muted()),
            LineKind::Ok => ("✓ ", theme::ok()),
            LineKind::Warn => ("! ", theme::warn()),
            LineKind::Error => ("✗ ", theme::error()),
        };
        let indent = glyph.chars().count();
        for (i, text) in wrap(&l.text, width.saturating_sub(indent))
            .into_iter()
            .enumerate()
        {
            let lead = if i == 0 {
                glyph.to_string()
            } else {
                " ".repeat(indent)
            };
            out.push(Line::styled(format!("{lead}{text}"), style));
        }
    }
    out
}

fn draw_confirm(frame: &mut Frame, screen: Rect, c: &Confirm) {
    let body = wrapped(&c.body, text_width(screen));
    let inner = dialog::open(
        frame,
        screen,
        &c.title,
        c.tone,
        WIDTH,
        body.len() as u16 + 4,
    );
    frame.render_widget(Paragraph::new(body), rows(inner, 0, u16::MAX));
    let key = if c.enter_confirms { "Enter" } else { "y" };
    dialog::footer(frame, inner, &[(key, c.verb), ("Esc", "cancel")]);
}

/// Text columns inside a standard dialog: borders and padding take four.
fn text_width(screen: Rect) -> usize {
    dialog::centered(WIDTH, 1, screen).width.saturating_sub(4) as usize
}

fn draw_message(
    frame: &mut Frame,
    screen: Rect,
    title: &str,
    tone: Tone,
    lines: &[MessageLine],
    scroll: usize,
) {
    let body = wrapped(lines, text_width(screen));
    let inner = dialog::open(frame, screen, title, tone, WIDTH, body.len() as u16 + 4);
    let area = rows(inner, 0, u16::MAX);
    let hidden = body.len().saturating_sub(area.height as usize);
    frame.render_widget(
        Paragraph::new(body).scroll((scroll.min(hidden) as u16, 0)),
        area,
    );
    if hidden > 0 {
        dialog::footer(frame, inner, &[("↑↓", "scroll"), ("Enter", "close")]);
    } else {
        dialog::footer(frame, inner, &[("Enter", "close")]);
    }
}

fn draw_help(frame: &mut Frame, screen: Rect, app: &App) {
    let mut lines = Vec::new();
    for (i, (group, keys)) in keymap::help(app.tab).into_iter().enumerate() {
        if i > 0 {
            lines.push(Line::raw(""));
        }
        lines.push(Line::styled(group, theme::accent_bold()));
        for (key, label) in keys {
            lines.push(Line::from(vec![
                Span::styled(
                    format!("  {}", crate::tui::fmt::fit(key, 13)),
                    theme::bold(),
                ),
                Span::raw(label),
            ]));
        }
    }
    let height = lines.len() as u16 + 4;
    let inner = dialog::open(frame, screen, "Keys", Tone::Normal, WIDTH, height);
    frame.render_widget(Paragraph::new(lines), rows(inner, 0, u16::MAX));
    dialog::footer(frame, inner, &[("Esc", "close")]);
}

struct Prompt<'a> {
    title: &'a str,
    hint: &'a str,
    placeholder: &'a str,
    error: Option<&'a str>,
    verb: &'a str,
}

fn draw_prompt(frame: &mut Frame, screen: Rect, p: &Prompt, input: &Input) {
    let inner = dialog::open(frame, screen, p.title, Tone::Normal, WIDTH, 9);
    line(frame, row(inner, 0), Line::styled(p.hint, theme::muted()));
    let opts = FieldOpts {
        focused: true,
        placeholder: p.placeholder,
        ..Default::default()
    };
    text_input::draw_box(frame, rows(inner, 1, 3), input, "", opts);
    if let Some(e) = p.error {
        draw_preview(frame, row(inner, 4), Err(e));
    }
    dialog::footer(frame, inner, &[("Enter", p.verb), ("Esc", "cancel")]);
}

fn draw_list(frame: &mut Frame, area: Rect, items: Vec<ListItem>, state: &ListState) {
    let list = List::new(items)
        .highlight_style(theme::selected())
        .highlight_symbol("▸ ");
    frame.render_stateful_widget(list, area, &mut state.clone());
}

fn draw_pick_list(
    frame: &mut Frame,
    screen: Rect,
    title: &str,
    items: &[String],
    state: &ListState,
    verb: &str,
) {
    let height = (items.len() as u16).clamp(1, 14) + 4;
    let inner = dialog::open(frame, screen, title, Tone::Normal, WIDTH, height);
    if items.is_empty() {
        line(
            frame,
            row(inner, 0),
            Line::styled("Nothing found.", theme::muted()),
        );
        dialog::footer(frame, inner, &[("Esc", "cancel")]);
        return;
    }
    let area = rows(inner, 0, inner.height.saturating_sub(2));
    let items = items.iter().map(|s| ListItem::new(s.clone())).collect();
    draw_list(frame, area, items, state);
    dialog::footer(
        frame,
        inner,
        &[("↑↓", "select"), ("Enter", verb), ("Esc", "cancel")],
    );
}

fn draw_task_picker(frame: &mut Frame, screen: Rect, p: &TaskPicker, app: &App) {
    let title = format!("Start: pick a ticket in {}", p.project_code);
    let inner = dialog::open(frame, screen, &title, Tone::Normal, 96, 24);
    let opts = FieldOpts {
        focused: true,
        placeholder: "type to filter, or words to search the board for",
        ..Default::default()
    };
    text_input::draw_box(frame, rows(inner, 0, 3), &p.query, "", opts);

    let status = rows(inner, 3, 1);
    let list_area = rows(inner, 4, inner.height.saturating_sub(6));
    if p.loading {
        draw_searching(frame, status, app);
    } else {
        let source = if p.searched.trim().is_empty() {
            "your open tickets".to_string()
        } else {
            format!("tickets found for \"{}\"", p.searched.trim())
        };
        line(
            frame,
            status,
            Line::styled(
                format!("{} of {} {source}", p.filtered.len(), p.results.len()),
                theme::muted(),
            ),
        );
        if let Some(e) = &p.error {
            draw_preview(
                frame,
                list_area,
                Err(&format!("{e} Press Enter to try again.")),
            );
        } else if p.filtered.is_empty() {
            let text = if p.can_search() {
                "No match here. Press Enter to search the board."
            } else {
                "No open tickets assigned to you match."
            };
            line(frame, list_area, Line::styled(text, theme::muted()));
        }
    }
    let items = p
        .filtered
        .iter()
        .filter_map(|i| p.results.get(*i))
        .map(|t| {
            ListItem::new(Line::from(vec![
                Span::styled(format!("{}  ", t.key), theme::key()),
                Span::raw(t.title.clone()),
                Span::styled(format!("  {}", t.status), theme::muted()),
            ]))
        })
        .collect();
    if !p.filtered.is_empty() {
        draw_list(frame, list_area, items, &p.state);
    }
    let enter = if p.filtered.is_empty() {
        "search"
    } else {
        "pick"
    };
    dialog::footer(
        frame,
        inner,
        &[
            ("↑↓", "select"),
            ("Enter", enter),
            ("Ctrl-f", "search board"),
            ("Esc", "cancel"),
        ],
    );
}

fn task_line(key: &str, title: &str) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{key}  "), theme::key()),
        Span::raw(title.to_string()),
    ])
}

fn draw_start_form(
    frame: &mut Frame,
    screen: Rect,
    draft: &SessionDraft,
    start: &Input,
    error: Option<&str>,
    app: &App,
) {
    let inner = dialog::open(frame, screen, "Start", Tone::Normal, WIDTH, 9);
    line(
        frame,
        row(inner, 0),
        task_line(&draft.task.key, &draft.task.title),
    );
    let opts = FieldOpts {
        focused: true,
        placeholder: "now, or HHMM e.g. 0930",
        ..Default::default()
    };
    text_input::draw_field(frame, row(inner, 2), "Start", 8, start, opts);

    let now = Local::now();
    let preview = forms::start_time(start.value()).map(|hhmm| {
        let mut spans = vec![Span::raw(format!(
            "Starts at {}, logs to {}",
            colon_time(&hhmm),
            day_label(app.active_date)
        ))];
        if app.active_date == now.date_naive() && forms::is_later_today(&hhmm, now) {
            spans.push(Span::styled(
                "  ! later than now: the timer counts from yesterday",
                theme::warn(),
            ));
        }
        Line::from(spans)
    });
    let preview = match (&preview, error) {
        (_, Some(e)) => Err(e),
        (Ok(l), None) => Ok(l.clone()),
        (Err(e), None) => Err(e.as_str()),
    };
    draw_preview(frame, rows(inner, 4, 2), preview);
    dialog::footer(frame, inner, &[("Enter", "start"), ("Esc", "cancel")]);
}

fn draw_stop_form(
    frame: &mut Frame,
    screen: Rect,
    session: &Session,
    input: &Input,
    error: Option<&str>,
) {
    let inner = dialog::open(frame, screen, "Stop", Tone::Normal, WIDTH, 10);
    let key = session.task_key.as_deref().unwrap_or(&session.task_id);
    line(frame, row(inner, 0), task_line(key, &session.task_title));
    let start = session_start(session);
    line(
        frame,
        row(inner, 1),
        Line::from(vec![
            Span::styled(
                format!("started {}, running ", start.format("%H:%M")),
                theme::muted(),
            ),
            Span::styled(hms(Local::now() - start), theme::live()),
        ]),
    );
    let opts = FieldOpts {
        focused: true,
        placeholder: "now, or HHMM e.g. 1730",
        ..Default::default()
    };
    text_input::draw_field(frame, row(inner, 3), "Stop", 8, input, opts);

    let preview = forms::stop_time(session, input.value()).map(|(hhmm, minutes)| {
        Line::from(vec![
            Span::raw("Queues "),
            Span::styled(short_minutes(minutes), theme::duration()),
            Span::raw(format!(
                " ({}-{}) on {}",
                start.format("%H:%M"),
                colon_time(&hhmm),
                day_label(session.active_date)
            )),
        ])
    });
    let preview = match (&preview, error) {
        (_, Some(e)) => Err(e),
        (Ok(l), None) => Ok(l.clone()),
        (Err(e), None) => Err(e.as_str()),
    };
    draw_preview(frame, rows(inner, 5, 2), preview);
    dialog::footer(
        frame,
        inner,
        &[("Enter", "stop and queue"), ("Esc", "keep running")],
    );
}

fn draw_edit_pending(frame: &mut Frame, screen: Rect, e: &EditPending) {
    let title = format!("Edit #{}", e.idx);
    let inner = dialog::open(frame, screen, &title, Tone::Normal, WIDTH, 13);
    line(frame, row(inner, 0), Line::raw(e.task_label.clone()));
    line(
        frame,
        row(inner, 1),
        Line::styled(day_label_long(e.date), theme::muted()),
    );
    for (i, focus) in EditPendingFocus::ALL.into_iter().enumerate() {
        let input = match focus {
            EditPendingFocus::Start => &e.fields.start,
            EditPendingFocus::End => &e.fields.end,
            EditPendingFocus::Hours => &e.fields.hours,
            EditPendingFocus::Description => &e.fields.description,
        };
        let opts = FieldOpts {
            focused: focus == e.focus,
            placeholder: focus.placeholder(),
            ..Default::default()
        };
        let area = row(inner, 3 + i as u16);
        text_input::draw_field(frame, area, focus.label(), 12, input, opts);
    }
    let preview = edit::preview(&e.current, &e.fields);
    let result = match &preview {
        Ok((_, t)) => Ok(Line::from(vec![
            Span::styled("→ ", theme::accent()),
            Span::raw(edit::describe(t)),
        ])),
        Err(msg) => Err(msg.as_str()),
    };
    draw_preview(frame, rows(inner, 8, 2), result);
    dialog::footer(
        frame,
        inner,
        &[("Tab", "next field"), ("Enter", "save"), ("Esc", "cancel")],
    );
}

fn draw_auth_form(
    frame: &mut Frame,
    screen: Rect,
    draft: &AuthDraft,
    focus: AuthFieldFocus,
    error: Option<&str>,
) {
    let title = match draft {
        AuthDraft::Board { platform, .. } => match platform {
            BoardPlatform::Jira => "Log in: Jira board",
            BoardPlatform::ClickUp => "Log in: ClickUp board",
        },
        AuthDraft::Clock { platform, .. } => match platform {
            ClockPlatform::Jira => "Log in: Jira worklog",
            ClockPlatform::Clockify => "Log in: Clockify",
        },
    };
    let fields = draft.visible_fields();
    let n = fields.len() as u16;
    let inner = dialog::open(frame, screen, title, Tone::Normal, WIDTH, n + 7);
    for (i, field) in fields.into_iter().enumerate() {
        let (input, masked) = field_input(draft, field);
        let opts = FieldOpts {
            focused: field == focus,
            masked,
            placeholder: draft.placeholder(field),
        };
        let area = row(inner, i as u16);
        text_input::draw_field(frame, area, field.label(), 10, input, opts);
    }
    if let Some(e) = error {
        draw_preview(frame, rows(inner, n + 1, 2), Err(e));
    }
    dialog::footer(
        frame,
        inner,
        &[("Tab", "next field"), ("Enter", "save"), ("Esc", "cancel")],
    );
}

fn field_input(draft: &AuthDraft, field: AuthFieldFocus) -> (&Input, bool) {
    match draft {
        AuthDraft::Board {
            base_url,
            email,
            team_id,
            secret,
            ..
        } => match field {
            AuthFieldFocus::BaseUrl => (base_url, false),
            AuthFieldFocus::Email => (email, false),
            AuthFieldFocus::TeamId => (team_id, false),
            AuthFieldFocus::Secret => (secret, true),
        },
        AuthDraft::Clock {
            base_url,
            email,
            secret,
            ..
        } => match field {
            AuthFieldFocus::BaseUrl | AuthFieldFocus::TeamId => (base_url, false),
            AuthFieldFocus::Email => (email, false),
            AuthFieldFocus::Secret => (secret, true),
        },
    }
}

fn draw_date_picker(
    frame: &mut Frame,
    screen: Rect,
    state: &DatePickerState,
    session_running: bool,
) {
    let inner = dialog::open(frame, screen, "Day to log to", Tone::Normal, WIDTH, 9);
    let opts = FieldOpts {
        focused: true,
        placeholder: "YYYY-MM-DD",
        ..Default::default()
    };
    text_input::draw_field(frame, row(inner, 0), "Date", 8, &state.input, opts);
    let resolved = state.resolve();
    let preview = match (&resolved, &state.error) {
        (_, Some(e)) => Err(e.as_str()),
        (Ok(d), None) => Ok(Line::styled(
            format!(
                "{} {}",
                day_label_long(*d),
                relative_day(*d, Local::now().date_naive())
            ),
            theme::accent(),
        )),
        (Err(e), None) => Err(e.as_str()),
    };
    draw_preview(frame, row(inner, 2), preview);
    if session_running {
        line(
            frame,
            row(inner, 3),
            Line::styled(
                "! The running session moves to this day too.",
                theme::warn(),
            ),
        );
    }
    frame.render_widget(
        Paragraph::new(Line::styled(
            "↑↓ day   PgUp/PgDn week   t today",
            theme::muted(),
        ))
        .alignment(Alignment::Center),
        row(inner, 5),
    );
    dialog::footer(frame, inner, &[("Enter", "save"), ("Esc", "cancel")]);
}

fn project_label(p: &ProjectConfig) -> String {
    if p.platform_project_name.is_empty() {
        p.code.clone()
    } else {
        format!("{}  {}", p.code, p.platform_project_name)
    }
}

fn clock_option_label(opt: &ClockOption) -> String {
    match opt {
        ClockOption::Existing(id) => id.clone(),
        ClockOption::Derive { board_id } => {
            format!("+ Jira worklog, with the login of board {board_id}")
        }
    }
}
