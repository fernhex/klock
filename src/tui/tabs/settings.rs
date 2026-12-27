use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{List, ListItem, ListState};
use ratatui::Frame;

use super::common::{empty_state, key_hint};
use crate::config::models::{BoardPlatform, ClockPlatform};
use crate::tui::app::App;
use crate::tui::state::{clamp_list_state, SettingsFocus};
use crate::tui::theme;

/// What a pane shows for one integration.
struct Row {
    platform: &'static str,
    id: String,
    email: String,
    url: String,
}

pub fn draw(frame: &mut Frame, app: &mut App, area: Rect) {
    let boards: Vec<Row> = app
        .config
        .boards
        .iter()
        .map(|b| Row {
            platform: match b.platform {
                BoardPlatform::Jira => "Jira",
                BoardPlatform::ClickUp => "ClickUp",
            },
            id: b.id.clone(),
            email: b.email.clone(),
            url: b.base_url.clone(),
        })
        .collect();
    let clocks: Vec<Row> = app
        .config
        .clocks
        .iter()
        .map(|c| Row {
            platform: match c.platform {
                ClockPlatform::Jira => "Jira worklog",
                ClockPlatform::Clockify => "Clockify",
            },
            id: c.id.clone(),
            email: c.email.clone(),
            url: c.base_url.clone(),
        })
        .collect();

    let ui = &mut app.settings_ui;
    clamp_list_state(&mut ui.board_state, boards.len());
    clamp_list_state(&mut ui.clock_state, clocks.len());
    let [left, right] =
        Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).areas(area);
    let on_boards = ui.focus == SettingsFocus::Boards;
    draw_pane(
        frame,
        left,
        "Boards",
        &boards,
        &mut ui.board_state,
        on_boards,
    );
    draw_pane(
        frame,
        right,
        "Clocks",
        &clocks,
        &mut ui.clock_state,
        !on_boards,
    );
}

fn draw_pane(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    rows: &[Row],
    state: &mut ListState,
    focused: bool,
) {
    let block = theme::panel(title, focused);
    if rows.is_empty() {
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let hint = if focused {
            key_hint(&[("a", "log in")])
        } else {
            Line::raw("")
        };
        empty_state(frame, inner, "None yet", hint);
        return;
    }
    let items: Vec<ListItem> = rows
        .iter()
        .map(|r| {
            ListItem::new(vec![
                Line::from(vec![
                    Span::raw(r.id.clone()),
                    Span::styled(format!("  {}", r.platform), theme::accent()),
                ]),
                Line::styled(format!("  {}", r.email), theme::muted()),
                Line::styled(format!("  {}", r.url), theme::muted()),
            ])
        })
        .collect();
    let mut list = List::new(items).block(block).highlight_symbol("▸ ");
    // Only the focused pane shows a highlight: that's the one `d` acts on.
    if focused {
        list = list.highlight_style(theme::selected());
    }
    frame.render_stateful_widget(list, area, state);
}
