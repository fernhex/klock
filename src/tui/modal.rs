use chrono::NaiveDate;
use ratatui::widgets::ListState;
use tui_input::Input;

use crate::boards::{RemoteProject, RemoteTask};
use crate::config::models::{BoardConfig, BoardPlatform, ClockPlatform};
use crate::services::pending::Times;
use crate::services::projects::{ClockOption, IntegrationKind};
use crate::tui::theme::Tone;
use crate::tui::widgets::date_picker::DatePickerState;
use crate::tui::widgets::fuzzy_select;

#[derive(Debug, Clone)]
pub enum Modal {
    Confirm(Confirm),
    /// A result to read (the push report). ↑/↓ scroll when it doesn't fit.
    Message {
        title: String,
        tone: Tone,
        lines: Vec<MessageLine>,
        scroll: usize,
    },
    Help,
    EditPending(Box<EditPending>),
    AddProjectCode {
        input: Input,
        error: Option<String>,
    },
    AddProjectKind {
        code: String,
        state: ListState,
    },
    AddProjectPickBoard {
        code: String,
        options: Vec<BoardConfig>,
        state: ListState,
    },
    AddProjectPickClock {
        code: String,
        options: Vec<ClockOption>,
        state: ListState,
    },
    AddProjectSearchQuery {
        code: String,
        board_id: String,
        input: Input,
    },
    AddProjectSearchResults {
        code: String,
        board_id: String,
        results: Vec<RemoteProject>,
        state: ListState,
        loading: bool,
        req_id: u64,
    },
    PickIntegrationToRemove {
        code: String,
        options: Vec<IntegrationRef>,
        state: ListState,
    },
    PickProject {
        state: ListState,
    },
    TaskPicker(Box<TaskPicker>),
    StartForm {
        draft: SessionDraft,
        start: Input,
        error: Option<String>,
    },
    StopForm {
        input: Input,
        error: Option<String>,
    },
    AuthBoardPlatform {
        state: ListState,
    },
    AuthClockPlatform {
        state: ListState,
    },
    AuthLoginForm {
        draft: AuthDraft,
        focus: AuthFieldFocus,
        error: Option<String>,
    },
    DatePicker {
        state: DatePickerState,
        /// A session is running: changing the date moves it too, so the dialog says so.
        session_running: bool,
    },
}

#[derive(Debug, Clone)]
pub struct Confirm {
    pub title: String,
    pub body: Vec<MessageLine>,
    pub tone: Tone,
    /// Label for the confirm key, e.g. "push" or "remove".
    pub verb: &'static str,
    /// Destructive actions need `y`; Enter alone does nothing, so a habit of pressing
    /// Enter can't delete anything.
    pub enter_confirms: bool,
    pub on_confirm: ConfirmAction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Normal,
    Muted,
    Ok,
    Warn,
    Error,
}

#[derive(Debug, Clone)]
pub struct MessageLine {
    pub kind: LineKind,
    pub text: String,
}

impl MessageLine {
    pub fn new(kind: LineKind, text: impl Into<String>) -> Self {
        Self {
            kind,
            text: text.into(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct TaskPicker {
    pub project_code: String,
    pub board_id: String,
    pub results: Vec<RemoteTask>,
    /// Indexes into `results` that match the filter, in order.
    pub filtered: Vec<usize>,
    /// Typed text. Filters `results` as you type; Enter with no match searches the board.
    pub query: Input,
    /// The query of the last board search ("" = all my open tasks).
    pub searched: String,
    pub state: ListState,
    pub loading: bool,
    /// Why the last board search failed. Enter tries again.
    pub error: Option<String>,
    pub req_id: u64,
}

impl TaskPicker {
    /// Recomputes the matches after the query or the results changed. Results of a board
    /// search for exactly this query all stay: the board matches more than plain text.
    pub fn refilter(&mut self) {
        let same = self.query.value().trim() == self.searched.trim();
        self.filtered = if same {
            (0..self.results.len()).collect()
        } else {
            let labels: Vec<String> = self
                .results
                .iter()
                .map(|t| format!("{} {} {}", t.key, t.title, t.status))
                .collect();
            fuzzy_select::recompute(&labels, self.query.value().trim())
        };
        self.state.select((!self.filtered.is_empty()).then_some(0));
    }

    /// The typed text hasn't been searched on the board yet, or the search failed.
    pub fn can_search(&self) -> bool {
        !self.loading && (self.error.is_some() || self.query.value().trim() != self.searched.trim())
    }
}

#[derive(Debug, Clone)]
pub struct EditPending {
    pub idx: u32,
    /// "[ABC-12] Fix login" for the dialog title.
    pub task_label: String,
    pub date: NaiveDate,
    pub current: Times,
    pub fields: PendingEditDraft,
    pub focus: EditPendingFocus,
}

#[derive(Debug, Clone)]
pub enum AuthDraft {
    Board {
        platform: BoardPlatform,
        base_url: Input,
        email: Input,
        team_id: Input,
        secret: Input,
    },
    Clock {
        platform: ClockPlatform,
        base_url: Input,
        email: Input,
        secret: Input,
    },
}

impl AuthDraft {
    pub fn board(platform: BoardPlatform) -> Self {
        let default_url = match platform {
            BoardPlatform::ClickUp => "https://api.clickup.com",
            BoardPlatform::Jira => "",
        };
        AuthDraft::Board {
            platform,
            base_url: Input::new(default_url.to_string()),
            email: Input::default(),
            team_id: Input::default(),
            secret: Input::default(),
        }
    }

    pub fn clock(platform: ClockPlatform) -> Self {
        let default_url = match platform {
            ClockPlatform::Clockify => "https://api.clockify.me",
            ClockPlatform::Jira => "",
        };
        AuthDraft::Clock {
            platform,
            base_url: Input::new(default_url.to_string()),
            email: Input::default(),
            secret: Input::default(),
        }
    }

    pub fn visible_fields(&self) -> Vec<AuthFieldFocus> {
        match self {
            AuthDraft::Board { platform, .. } => match platform {
                BoardPlatform::Jira => vec![
                    AuthFieldFocus::BaseUrl,
                    AuthFieldFocus::Email,
                    AuthFieldFocus::Secret,
                ],
                BoardPlatform::ClickUp => vec![
                    AuthFieldFocus::BaseUrl,
                    AuthFieldFocus::TeamId,
                    AuthFieldFocus::Email,
                    AuthFieldFocus::Secret,
                ],
            },
            AuthDraft::Clock { .. } => vec![
                AuthFieldFocus::BaseUrl,
                AuthFieldFocus::Email,
                AuthFieldFocus::Secret,
            ],
        }
    }

    /// Placeholder text for a field, so the expected shape is visible before typing.
    pub fn placeholder(&self, field: AuthFieldFocus) -> &'static str {
        match field {
            AuthFieldFocus::BaseUrl => "https://your-site.atlassian.net",
            AuthFieldFocus::TeamId => "ClickUp workspace ID",
            AuthFieldFocus::Email => "you@example.com",
            AuthFieldFocus::Secret => "stored in the system keyring",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthFieldFocus {
    BaseUrl,
    TeamId,
    Email,
    Secret,
}

impl AuthFieldFocus {
    pub fn label(self) -> &'static str {
        match self {
            AuthFieldFocus::BaseUrl => "Base URL",
            AuthFieldFocus::TeamId => "Team ID",
            AuthFieldFocus::Email => "Email",
            AuthFieldFocus::Secret => "API token",
        }
    }
}

#[derive(Debug, Clone)]
pub struct SessionDraft {
    pub project_code: String,
    pub board_id: String,
    pub task: RemoteTask,
}

#[derive(Debug, Clone)]
pub enum ConfirmAction {
    RemovePending(u32),
    LogoutBoard(String),
    LogoutClock(String),
    RemoveProjectIntegration {
        code: String,
        kind: IntegrationKind,
        id: String,
    },
    /// Push one date, or every date with `None`.
    PushPending(Option<NaiveDate>),
}

#[derive(Debug, Clone)]
pub struct PendingEditDraft {
    pub start: Input,
    pub end: Input,
    pub hours: Input,
    pub description: Input,
    /// Field values when the dialog opened. Only changed fields go into the patch,
    /// so an untouched hours field doesn't conflict with a new start or end.
    pub initial_start: String,
    pub initial_end: String,
    pub initial_hours: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditPendingFocus {
    Start,
    End,
    Hours,
    Description,
}

impl EditPendingFocus {
    pub const ALL: [EditPendingFocus; 4] = [
        EditPendingFocus::Start,
        EditPendingFocus::End,
        EditPendingFocus::Hours,
        EditPendingFocus::Description,
    ];

    pub fn next(self) -> Self {
        let i = Self::ALL.iter().position(|f| *f == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }

    pub fn prev(self) -> Self {
        let i = Self::ALL.iter().position(|f| *f == self).unwrap_or(0);
        Self::ALL[(i + Self::ALL.len() - 1) % Self::ALL.len()]
    }

    pub fn label(self) -> &'static str {
        match self {
            EditPendingFocus::Start => "Start",
            EditPendingFocus::End => "End",
            EditPendingFocus::Hours => "Duration",
            EditPendingFocus::Description => "Description",
        }
    }

    pub fn placeholder(self) -> &'static str {
        match self {
            EditPendingFocus::Start | EditPendingFocus::End => "HHMM, e.g. 0930",
            EditPendingFocus::Hours => "1h 30m, 90m, 1.5 or 1:30",
            EditPendingFocus::Description => "worklog comment",
        }
    }
}

#[derive(Debug, Clone)]
pub struct IntegrationRef {
    pub kind: IntegrationKind,
    pub id: String,
    pub label: String,
}
