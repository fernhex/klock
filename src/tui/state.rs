use std::time::Instant;

use ratatui::widgets::ListState;

use crate::services::summary::SummaryRow;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Today,
    Pending,
    Projects,
    Settings,
}

impl Tab {
    pub const ALL: [Tab; 4] = [Tab::Today, Tab::Pending, Tab::Projects, Tab::Settings];

    pub fn title(self) -> &'static str {
        match self {
            Tab::Today => "Today",
            Tab::Pending => "Pending",
            Tab::Projects => "Projects",
            Tab::Settings => "Settings",
        }
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|t| *t == self).unwrap()
    }

    pub fn next(self) -> Tab {
        let i = (self.index() + 1) % Self::ALL.len();
        Self::ALL[i]
    }

    pub fn prev(self) -> Tab {
        let i = (self.index() + Self::ALL.len() - 1) % Self::ALL.len();
        Self::ALL[i]
    }
}

#[derive(Debug, Default)]
pub struct TodayState {
    pub summary_rows: Vec<SummaryRow>,
    /// The summary request in flight. A newer request (date change, push) replaces it,
    /// so a slow answer for the old date can't end up on screen.
    pub summary_req: Option<u64>,
    pub last_summary_fetch: Option<Instant>,
}

impl TodayState {
    pub fn loading(&self) -> bool {
        self.summary_req.is_some()
    }
}

#[derive(Debug, Default)]
pub struct ProjectsState {
    pub list_state: ListState,
}

#[derive(Debug, Default)]
pub struct PendingUiState {
    /// The selected entry's pending idx. Kept by idx, not row, so the selection stays
    /// on the same entry when the list is regrouped after an edit or a push.
    pub selected: Option<u32>,
    /// Scroll position of the list (rows include day headers and notes).
    pub list_state: ListState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsFocus {
    #[default]
    Boards,
    Clocks,
}

#[derive(Debug, Default)]
pub struct SettingsState {
    pub focus: SettingsFocus,
    pub board_state: ListState,
    pub clock_state: ListState,
}

pub fn clamp_list_state(state: &mut ListState, len: usize) {
    if len == 0 {
        state.select(None);
        return;
    }
    match state.selected() {
        Some(i) if i >= len => state.select(Some(len - 1)),
        None => state.select(Some(0)),
        _ => {}
    }
}
