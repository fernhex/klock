use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{List, ListItem, Paragraph, Wrap};
use ratatui::Frame;

use super::common::{empty_state, key_hint};
use crate::config::models::ProjectConfig;
use crate::tui::app::App;
use crate::tui::fmt::count;
use crate::tui::state::clamp_list_state;
use crate::tui::theme;

pub fn draw(frame: &mut Frame, app: &mut App, area: Rect) {
    if app.config.projects.is_empty() {
        let block = theme::panel("Projects", true);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let (title, hint) = if app.config.boards.is_empty() {
            (
                "Log in to a board first",
                key_hint(&[("4", "open Settings")]),
            )
        } else {
            ("No projects linked", key_hint(&[("a", "link a project")]))
        };
        empty_state(frame, inner, title, hint);
        return;
    }
    clamp_list_state(&mut app.projects.list_state, app.config.projects.len());

    let [left, right] =
        Layout::horizontal([Constraint::Length(24), Constraint::Min(0)]).areas(area);
    let items: Vec<ListItem> = app
        .config
        .projects
        .iter()
        .map(|p| ListItem::new(p.code.clone()))
        .collect();
    let list = List::new(items)
        .block(theme::panel("Projects", true))
        .highlight_style(theme::selected())
        .highlight_symbol("▸ ");
    frame.render_stateful_widget(list, left, &mut app.projects.list_state);

    let idx = app.projects.list_state.selected().unwrap_or(0);
    draw_detail(frame, right, &app.config.projects[idx], app);
}

fn draw_detail(frame: &mut Frame, area: Rect, project: &ProjectConfig, app: &App) {
    let block = theme::panel(&project.code, false);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let mut lines = vec![
        Line::from(vec![
            Span::styled(project.platform_project_name.clone(), theme::bold()),
            Span::styled(
                format!("  id {}", project.platform_project_id),
                theme::muted(),
            ),
        ]),
        Line::raw(""),
        Line::styled("Boards (where tickets come from)", theme::accent()),
    ];
    let boards = &app.config.boards;
    lines.extend(integration_lines(&project.board_ids, |id| {
        boards
            .iter()
            .find(|b| b.id == id)
            .map(|b| (b.email.clone(), b.base_url.clone()))
    }));
    lines.push(Line::raw(""));
    lines.push(Line::styled(
        "Clocks (where time is logged)",
        theme::accent(),
    ));
    let clocks = &app.config.clocks;
    lines.extend(integration_lines(&project.clock_ids, |id| {
        clocks
            .iter()
            .find(|c| c.id == id)
            .map(|c| (c.email.clone(), c.base_url.clone()))
    }));

    let queued = app
        .pending
        .entries
        .iter()
        .filter(|e| e.project_code == project.code)
        .count();
    lines.push(Line::raw(""));
    lines.push(Line::styled(
        format!("{} in the queue", count(queued, "entry", "entries")),
        theme::muted(),
    ));
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
}

/// One line per linked integration; `find` returns its email and URL.
fn integration_lines(
    ids: &[String],
    find: impl Fn(&str) -> Option<(String, String)>,
) -> Vec<Line<'static>> {
    if ids.is_empty() {
        return vec![Line::styled("  none: press a to link one", theme::muted())];
    }
    ids.iter()
        .map(|id| match find(id) {
            Some((email, url)) => Line::from(vec![
                Span::raw(format!("  {id}")),
                Span::styled(format!("  {email}  {url}"), theme::muted()),
            ]),
            None => Line::from(vec![
                Span::raw(format!("  {id}")),
                Span::styled("  ! missing from config", theme::warn()),
            ]),
        })
        .collect()
}
