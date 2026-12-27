use ratatui::layout::Rect;
use ratatui::Frame;

use crate::tui::app::App;
use crate::tui::state::Tab;

pub mod common;
pub mod pending;
pub mod projects;
pub mod settings;
pub mod today;

pub fn draw_active(frame: &mut Frame, app: &mut App, area: Rect) {
    match app.tab {
        Tab::Today => today::draw(frame, app, area),
        Tab::Pending => pending::draw(frame, app, area),
        Tab::Projects => projects::draw(frame, app, area),
        Tab::Settings => settings::draw(frame, app, area),
    }
}
