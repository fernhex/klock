use std::collections::HashMap;

use chrono::{Duration, Local, NaiveDate};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::widgets::ListState;
use tokio::sync::mpsc;
use tui_input::Input;

use crate::boards::RemoteTask;
use crate::config::models::{AppConfig, PendingEntry, PendingStore, Session};
use crate::services::audit::{audit, clocks_of, entry_minutes, entry_minutes_of};
use crate::services::pending::{PushReport, Times};
use crate::services::projects::{
    clock_options_for, pending_affected_by_clock_unlink, ClockOption, IntegrationKind,
};
use crate::services::sessions::{build_session, first_board_for_project, resolve_project};
use crate::tui::event::Event;
use crate::tui::fmt::{count, day_label, day_label_long, short_minutes};
use crate::tui::keymap::Action;
use crate::tui::messages::{ClockChoice, ServiceCommand, ServiceResult};
use crate::tui::modal::{
    AuthDraft, AuthFieldFocus, Confirm, ConfirmAction, EditPending, EditPendingFocus,
    IntegrationRef, LineKind, MessageLine, Modal, PendingEditDraft, SessionDraft, TaskPicker,
};
use crate::tui::state::{
    clamp_list_state, PendingUiState, ProjectsState, SettingsFocus, SettingsState, Tab, TodayState,
};
use crate::tui::tabs::common::{note_text, span_label, task_key};
use crate::tui::tabs::pending::display_order;
use crate::tui::theme::Tone;
use crate::tui::widgets::date_picker::{self, DatePickerState};
use crate::tui::widgets::spinner::SpinnerState;
use crate::tui::widgets::toast::Toast;
use crate::tui::widgets::{scroll_list, text_input};
use crate::tui::{edit, forms};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InflightKind {
    FetchSummary,
    StartSession,
    StopSession,
    PushPending,
    EditPending,
    RemovePending,
    SetActiveDate,
    SearchProjects,
    SearchTasks,
    FindLastTask,
    AddProject,
    RemoveProjectIntegration,
    AuthLogin,
    AuthLogout,
}

pub struct App {
    pub config: AppConfig,
    pub pending: PendingStore,
    pub session: Option<Session>,
    pub active_date: NaiveDate,
    /// The calendar day at the last tick, to notice midnight.
    calendar_day: NaiveDate,

    pub tab: Tab,
    pub today: TodayState,
    pub projects: ProjectsState,
    pub pending_ui: PendingUiState,
    pub settings_ui: SettingsState,

    pub modals: Vec<Modal>,
    pub toast: Option<Toast>,
    pub spinner: SpinnerState,

    pub inflight: HashMap<u64, InflightKind>,
    pub next_req_id: u64,

    pub cmd_tx: mpsc::Sender<ServiceCommand>,
    pub should_quit: bool,
}

fn first_selected() -> ListState {
    ListState::default().with_selected(Some(0))
}

impl App {
    pub fn new(
        cmd_tx: mpsc::Sender<ServiceCommand>,
        config: AppConfig,
        pending: PendingStore,
        session: Option<Session>,
        active_date: NaiveDate,
    ) -> Self {
        let mut app = Self {
            config,
            pending: PendingStore::default(),
            session,
            active_date,
            calendar_day: Local::now().date_naive(),
            tab: Tab::Today,
            today: TodayState::default(),
            projects: ProjectsState::default(),
            pending_ui: PendingUiState::default(),
            settings_ui: SettingsState::default(),
            modals: Vec::new(),
            toast: None,
            spinner: SpinnerState::default(),
            inflight: HashMap::new(),
            next_req_id: 0,
            cmd_tx,
            should_quit: false,
        };
        app.set_pending(pending);
        app
    }

    pub fn is_running(&self) -> bool {
        !self.should_quit
    }

    pub fn issue_req(&mut self, kind: InflightKind) -> u64 {
        self.next_req_id = self.next_req_id.wrapping_add(1);
        let id = self.next_req_id;
        self.inflight.insert(id, kind);
        id
    }

    pub fn cancel_inflight(&mut self, req_id: u64) {
        self.inflight.remove(&req_id);
    }

    fn is_inflight(&self, kind: InflightKind) -> bool {
        self.inflight.values().any(|k| *k == kind)
    }

    /// What the status bar says while a slow request runs.
    pub fn busy_label(&self) -> Option<&'static str> {
        if self.is_inflight(InflightKind::PushPending) {
            Some("pushing")
        } else if self.is_inflight(InflightKind::FetchSummary) {
            Some("reading clocks")
        } else {
            None
        }
    }

    /// A push rewrites the queue file when it finishes, so anything that changes the queue
    /// has to wait for it, and a push has to wait for a change being saved.
    fn queue_is_busy(&mut self) -> bool {
        let busy = self.inflight.values().any(|k| {
            matches!(
                k,
                InflightKind::PushPending
                    | InflightKind::EditPending
                    | InflightKind::RemovePending
                    | InflightKind::StopSession
            )
        });
        if busy {
            self.toast = Some(Toast::warn(
                "The queue is being pushed or saved. Try again when it is done.",
            ));
        }
        busy
    }

    fn send(&mut self, cmd: ServiceCommand) {
        if self.cmd_tx.try_send(cmd).is_err() {
            // The request never left: forget it, or the app would wait for it forever.
            self.inflight.remove(&self.next_req_id);
            self.toast = Some(Toast::error("Too many requests at once. Try again."));
        }
    }

    /// Replaces the queue and keeps the selection on the same entry. If that entry is gone,
    /// the one that took its place is selected.
    fn set_pending(&mut self, store: PendingStore) {
        let selected = self.pending_ui.selected;
        let old_pos = display_order(&self.pending.entries)
            .iter()
            .position(|i| Some(*i) == selected);
        self.pending = store;
        let order = display_order(&self.pending.entries);
        if selected.is_some_and(|s| order.contains(&s)) {
            return;
        }
        self.pending_ui.selected = match old_pos {
            Some(p) => order.get(p).or(order.last()).copied(),
            None => audit(&self.pending.entries, Some(self.active_date))
                .first()
                .map(|d| d.entries[0].idx)
                .or(order.first().copied()),
        };
    }

    fn selected_entry(&self) -> Option<&PendingEntry> {
        let idx = self.pending_ui.selected?;
        self.pending.entries.iter().find(|e| e.idx == idx)
    }

    /// Reads the logged time for the active date, unless that is already happening.
    pub fn kickoff_summary_fetch(&mut self) {
        if !self.today.loading() {
            self.refetch_summary();
        }
    }

    /// Reads it again even if a request is running: that one is for old data.
    fn refetch_summary(&mut self) {
        if let Some(stale) = self.today.summary_req.take() {
            self.cancel_inflight(stale);
        }
        let req_id = self.issue_req(InflightKind::FetchSummary);
        self.today.summary_req = Some(req_id);
        self.send(ServiceCommand::FetchSummary {
            req_id,
            date: self.active_date,
        });
    }

    pub fn on_event(&mut self, ev: Event) {
        match ev {
            Event::Tick => {
                self.tick();
                self.follow_calendar(Local::now().date_naive());
            }
            Event::Resize => {}
            Event::Key(key) => self.on_key(key),
            Event::Service(msg) => self.on_service(msg),
        }
    }

    fn tick(&mut self) {
        self.spinner.advance();
        if self.toast.as_ref().is_some_and(|t| t.is_expired()) {
            self.toast = None;
        }
    }

    /// At midnight, moves on from "today" to the new day. A day picked on purpose stays,
    /// and a running session keeps its start date until it is stopped.
    fn follow_calendar(&mut self, now: NaiveDate) {
        if now == self.calendar_day
            || self.session.is_some()
            || self.is_inflight(InflightKind::SetActiveDate)
        {
            return;
        }
        let was_today = self.active_date == self.calendar_day;
        self.calendar_day = now;
        if was_today {
            self.set_date(now);
        }
    }

    fn on_key(&mut self, key: KeyEvent) {
        if !self.modals.is_empty() {
            self.handle_modal_key(key);
            return;
        }
        // Ctrl and Alt combinations are never list movement.
        if !key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
            && self.handle_tab_nav_key(key)
        {
            return;
        }
        if let Some(a) = crate::tui::keymap::action_for(self.tab, key) {
            self.dispatch_action(a);
        }
    }

    fn handle_tab_nav_key(&mut self, key: KeyEvent) -> bool {
        match self.tab {
            Tab::Settings => {
                let (state, len) = match self.settings_ui.focus {
                    SettingsFocus::Boards => {
                        (&mut self.settings_ui.board_state, self.config.boards.len())
                    }
                    SettingsFocus::Clocks => {
                        (&mut self.settings_ui.clock_state, self.config.clocks.len())
                    }
                };
                scroll_list::handle_key(state, key, len)
            }
            Tab::Pending => {
                let order = display_order(&self.pending.entries);
                let pos = order
                    .iter()
                    .position(|i| Some(*i) == self.pending_ui.selected);
                let mut rows = ListState::default().with_selected(pos);
                let handled = scroll_list::handle_key(&mut rows, key, order.len());
                if handled {
                    self.pending_ui.selected = rows.selected().map(|i| order[i]);
                }
                handled
            }
            Tab::Projects => {
                let len = self.config.projects.len();
                scroll_list::handle_key(&mut self.projects.list_state, key, len)
            }
            Tab::Today => false,
        }
    }

    fn handle_modal_key(&mut self, key: KeyEvent) {
        let Some(top) = self.modals.last_mut() else {
            return;
        };
        match top {
            Modal::Confirm(c) => match key.code {
                KeyCode::Char('y' | 'Y') => self.accept_confirm(),
                KeyCode::Enter if c.enter_confirms => self.accept_confirm(),
                KeyCode::Char('n' | 'N') | KeyCode::Esc => {
                    self.modals.pop();
                }
                _ => {}
            },
            Modal::Message { scroll, lines, .. } => match key.code {
                KeyCode::Down | KeyCode::Char('j') => {
                    // A line can wrap, so allow more than one step per line. Drawing
                    // stops at the end.
                    *scroll = (*scroll + 1).min(lines.len() * 4);
                }
                KeyCode::Up | KeyCode::Char('k') => *scroll = scroll.saturating_sub(1),
                KeyCode::Enter | KeyCode::Esc | KeyCode::Char('q' | ' ') => {
                    self.modals.pop();
                }
                _ => {}
            },
            Modal::Help => {
                self.modals.pop();
            }
            Modal::EditPending(_) => self.handle_edit_pending_key(key),
            Modal::AddProjectCode { .. } => self.handle_add_project_code_key(key),
            Modal::AddProjectKind { .. } => self.handle_add_project_kind_key(key),
            Modal::AddProjectPickBoard { .. } => self.handle_add_project_pick_board_key(key),
            Modal::AddProjectPickClock { .. } => self.handle_add_project_pick_clock_key(key),
            Modal::AddProjectSearchQuery { .. } => self.handle_add_project_search_query_key(key),
            Modal::AddProjectSearchResults { .. } => {
                self.handle_add_project_search_results_key(key)
            }
            Modal::PickIntegrationToRemove { .. } => self.handle_pick_integration_key(key),
            Modal::PickProject { .. } => self.handle_pick_project_key(key),
            Modal::TaskPicker(_) => self.handle_task_picker_key(key),
            Modal::StartForm { .. } => self.handle_start_form_key(key),
            Modal::StopForm { .. } => self.handle_stop_form_key(key),
            Modal::AuthBoardPlatform { .. } => self.handle_auth_board_platform_key(key),
            Modal::AuthClockPlatform { .. } => self.handle_auth_clock_platform_key(key),
            Modal::AuthLoginForm { .. } => self.handle_auth_login_form_key(key),
            Modal::DatePicker { .. } => self.handle_date_picker_key(key),
        }
    }

    fn accept_confirm(&mut self) {
        if let Some(Modal::Confirm(c)) = self.modals.pop() {
            self.run_confirm_action(c.on_confirm);
        }
    }

    fn handle_date_picker_key(&mut self, key: KeyEvent) {
        let Some(Modal::DatePicker { state, .. }) = self.modals.last_mut() else {
            return;
        };
        match key.code {
            KeyCode::Esc => {
                self.modals.pop();
            }
            KeyCode::Enter => match state.resolve() {
                Ok(date) => {
                    self.modals.pop();
                    self.set_date(date);
                }
                Err(e) => {
                    state.error = Some(e);
                }
            },
            _ => {
                date_picker::handle_key(state, key);
            }
        }
    }

    fn set_date(&mut self, date: NaiveDate) {
        // One at a time: the next step counts from the date this one saves.
        if date == self.active_date || self.is_inflight(InflightKind::SetActiveDate) {
            return;
        }
        let req_id = self.issue_req(InflightKind::SetActiveDate);
        self.send(ServiceCommand::SetActiveDate { req_id, date });
    }

    /// `[`, `]` and `t`. Refused while tracking, because the session would move too; the
    /// date dialog says so and still allows it.
    fn step_date(&mut self, date: NaiveDate) {
        if self.session.is_some() && date != self.active_date {
            self.toast = Some(Toast::warn(
                "A session is running and would move to that day. Stop it first, or press D to move it.",
            ));
            return;
        }
        self.set_date(date);
    }

    fn handle_auth_board_platform_key(&mut self, key: KeyEvent) {
        let Some(Modal::AuthBoardPlatform { state }) = self.modals.last_mut() else {
            return;
        };
        let len = 2usize;
        match key.code {
            KeyCode::Esc => {
                self.modals.pop();
            }
            KeyCode::Enter => {
                let sel = state.selected().unwrap_or(0);
                let platform = if sel == 0 {
                    crate::config::models::BoardPlatform::Jira
                } else {
                    crate::config::models::BoardPlatform::ClickUp
                };
                let draft = AuthDraft::board(platform);
                self.modals.pop();
                self.modals.push(Modal::AuthLoginForm {
                    draft,
                    focus: AuthFieldFocus::BaseUrl,
                    error: None,
                });
            }
            _ => {
                scroll_list::handle_key(state, key, len);
            }
        }
    }

    fn handle_auth_clock_platform_key(&mut self, key: KeyEvent) {
        let Some(Modal::AuthClockPlatform { state }) = self.modals.last_mut() else {
            return;
        };
        let len = 2usize;
        match key.code {
            KeyCode::Esc => {
                self.modals.pop();
            }
            KeyCode::Enter => {
                let sel = state.selected().unwrap_or(0);
                let platform = if sel == 0 {
                    crate::config::models::ClockPlatform::Jira
                } else {
                    crate::config::models::ClockPlatform::Clockify
                };
                let draft = AuthDraft::clock(platform);
                self.modals.pop();
                self.modals.push(Modal::AuthLoginForm {
                    draft,
                    focus: AuthFieldFocus::BaseUrl,
                    error: None,
                });
            }
            _ => {
                scroll_list::handle_key(state, key, len);
            }
        }
    }

    fn handle_auth_login_form_key(&mut self, key: KeyEvent) {
        let Some(Modal::AuthLoginForm {
            draft,
            focus,
            error,
        }) = self.modals.last_mut()
        else {
            return;
        };
        match key.code {
            KeyCode::Esc => {
                self.modals.pop();
            }
            KeyCode::Tab => {
                *focus = next_visible_focus(draft, *focus, false);
            }
            KeyCode::BackTab => {
                *focus = next_visible_focus(draft, *focus, true);
            }
            KeyCode::Enter => {
                let submit_res = submit_auth_form(&self.config, draft);
                match submit_res {
                    Err(msg) => {
                        *error = Some(msg);
                    }
                    Ok((cmd, kind)) => {
                        self.modals.pop();
                        let req_id = self.issue_req(kind);
                        let cmd = with_req_id(cmd, req_id);
                        self.send(cmd);
                    }
                }
            }
            _ => {
                *error = None;
                let input = field_input_mut(draft, *focus);
                text_input::handle_key(input, key);
            }
        }
    }

    fn handle_pick_project_key(&mut self, key: KeyEvent) {
        let Some(Modal::PickProject { state }) = self.modals.last_mut() else {
            return;
        };
        let len = self.config.projects.len();
        match key.code {
            KeyCode::Esc => {
                self.modals.pop();
            }
            KeyCode::Enter => {
                if len == 0 {
                    return;
                }
                let idx = state.selected().unwrap_or(0).min(len - 1);
                let code = self.config.projects[idx].code.clone();
                self.modals.pop();
                self.open_task_picker(code);
            }
            _ => {
                scroll_list::handle_key(state, key, len);
            }
        }
    }

    /// The board tickets of `code` come from, or a toast saying why there is none.
    fn board_for(&mut self, code: &str) -> Option<String> {
        let board = resolve_project(&self.config, code)
            .and_then(|p| first_board_for_project(&self.config, p))
            .map(|b| b.id.clone());
        match board {
            Ok(id) => Some(id),
            Err(e) => {
                self.toast = Some(Toast::error(e.to_string()));
                None
            }
        }
    }

    /// Opens the picker and lists my open tickets straight away.
    fn open_task_picker(&mut self, project_code: String) {
        let Some(board_id) = self.board_for(&project_code) else {
            return;
        };
        self.modals.push(Modal::TaskPicker(Box::new(TaskPicker {
            project_code,
            board_id,
            results: Vec::new(),
            filtered: Vec::new(),
            query: Input::default(),
            searched: String::new(),
            state: ListState::default(),
            loading: false,
            error: None,
            req_id: 0,
        })));
        self.search_board();
    }

    /// Searches the board for the picker's text, replacing a search still running.
    fn search_board(&mut self) {
        let req_id = self.issue_req(InflightKind::SearchTasks);
        let Some(Modal::TaskPicker(p)) = self.modals.last_mut() else {
            self.cancel_inflight(req_id);
            return;
        };
        let stale = std::mem::replace(&mut p.req_id, req_id);
        p.searched = p.query.value().trim().to_string();
        p.loading = true;
        p.error = None;
        p.results.clear();
        p.refilter();
        let cmd = ServiceCommand::SearchTasks {
            req_id,
            project_code: p.project_code.clone(),
            query: p.searched.clone(),
        };
        self.cancel_inflight(stale);
        self.send(cmd);
    }

    fn handle_task_picker_key(&mut self, key: KeyEvent) {
        let Some(Modal::TaskPicker(p)) = self.modals.last_mut() else {
            return;
        };
        match key.code {
            KeyCode::Esc => {
                let stale = p.req_id;
                self.modals.pop();
                self.cancel_inflight(stale);
            }
            KeyCode::Char('f') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.search_board();
            }
            KeyCode::Enter => {
                let picked = p
                    .state
                    .selected()
                    .and_then(|i| p.filtered.get(i))
                    .and_then(|i| p.results.get(*i))
                    .cloned();
                match picked {
                    Some(task) => {
                        let draft = SessionDraft {
                            project_code: p.project_code.clone(),
                            board_id: p.board_id.clone(),
                            task,
                        };
                        let stale = p.req_id;
                        self.modals.pop();
                        self.cancel_inflight(stale);
                        self.open_start_form(draft);
                    }
                    None if p.can_search() => self.search_board(),
                    None => {}
                }
            }
            KeyCode::Up
            | KeyCode::Down
            | KeyCode::PageUp
            | KeyCode::PageDown
            | KeyCode::Home
            | KeyCode::End => {
                scroll_list::handle_key(&mut p.state, key, p.filtered.len());
            }
            _ => {
                let before = p.query.value().to_string();
                text_input::handle_key(&mut p.query, key);
                // Moving the cursor keeps the selection; only new text filters again.
                if p.query.value() != before {
                    p.refilter();
                }
            }
        }
    }

    fn open_start_form(&mut self, draft: SessionDraft) {
        self.modals.push(Modal::StartForm {
            draft,
            start: Input::default(),
            error: None,
        });
    }

    fn handle_start_form_key(&mut self, key: KeyEvent) {
        let Some(Modal::StartForm {
            draft,
            start,
            error,
        }) = self.modals.last_mut()
        else {
            return;
        };
        match key.code {
            KeyCode::Esc => {
                self.modals.pop();
            }
            KeyCode::Enter => {
                let hhmm = match forms::start_time(start.value()) {
                    Ok(t) => t,
                    Err(e) => {
                        *error = Some(e);
                        return;
                    }
                };
                let project = match resolve_project(&self.config, &draft.project_code) {
                    Ok(p) => p,
                    Err(e) => {
                        *error = Some(e.to_string());
                        return;
                    }
                };
                let session = build_session(
                    project,
                    draft.board_id.clone(),
                    draft.task.clone(),
                    Some(hhmm),
                    self.active_date,
                );
                self.modals.pop();
                let req_id = self.issue_req(InflightKind::StartSession);
                self.send(ServiceCommand::StartSession { req_id, session });
            }
            _ => {
                text_input::handle_key(start, key);
                *error = None;
            }
        }
    }

    fn handle_stop_form_key(&mut self, key: KeyEvent) {
        let Some(Modal::StopForm { input, error }) = self.modals.last_mut() else {
            return;
        };
        match key.code {
            KeyCode::Esc => {
                self.modals.pop();
            }
            KeyCode::Enter => {
                let Some(session) = &self.session else {
                    self.modals.pop();
                    return;
                };
                let stop_time = match forms::stop_time(session, input.value()) {
                    Ok((t, _)) => t,
                    Err(e) => {
                        *error = Some(e);
                        return;
                    }
                };
                self.modals.pop();
                if self.queue_is_busy() {
                    return;
                }
                let req_id = self.issue_req(InflightKind::StopSession);
                self.send(ServiceCommand::StopSession { req_id, stop_time });
            }
            _ => {
                text_input::handle_key(input, key);
                *error = None;
            }
        }
    }

    fn handle_edit_pending_key(&mut self, key: KeyEvent) {
        let Some(Modal::EditPending(e)) = self.modals.last_mut() else {
            return;
        };
        match key.code {
            KeyCode::Esc => {
                self.modals.pop();
            }
            KeyCode::Tab | KeyCode::Down => e.focus = e.focus.next(),
            KeyCode::BackTab | KeyCode::Up => e.focus = e.focus.prev(),
            KeyCode::Enter => {
                // The dialog already shows why an edit is invalid, so just stay open.
                let Ok((patch, _)) = edit::preview(&e.current, &e.fields) else {
                    return;
                };
                let idx = e.idx;
                self.modals.pop();
                if self.queue_is_busy() {
                    return;
                }
                let req_id = self.issue_req(InflightKind::EditPending);
                self.send(ServiceCommand::EditPending { req_id, idx, patch });
            }
            _ => {
                let input = match e.focus {
                    EditPendingFocus::Hours => &mut e.fields.hours,
                    EditPendingFocus::Start => &mut e.fields.start,
                    EditPendingFocus::End => &mut e.fields.end,
                    EditPendingFocus::Description => &mut e.fields.description,
                };
                text_input::handle_key(input, key);
            }
        }
    }

    fn handle_add_project_code_key(&mut self, key: KeyEvent) {
        let Some(Modal::AddProjectCode { input, error }) = self.modals.last_mut() else {
            return;
        };
        match key.code {
            KeyCode::Esc => {
                self.modals.pop();
            }
            KeyCode::Enter => {
                let code = input.value().trim().to_string();
                if code.is_empty() {
                    *error = Some("Type a project code.".into());
                    return;
                }
                self.modals.pop();
                self.modals.push(Modal::AddProjectKind {
                    code,
                    state: {
                        let mut s = ListState::default();
                        s.select(Some(0));
                        s
                    },
                });
            }
            _ => {
                text_input::handle_key(input, key);
                *error = None;
            }
        }
    }

    fn handle_add_project_kind_key(&mut self, key: KeyEvent) {
        let Some(Modal::AddProjectKind { code, state }) = self.modals.last_mut() else {
            return;
        };
        let len = 2usize;
        match key.code {
            KeyCode::Esc => {
                self.modals.pop();
            }
            KeyCode::Enter => {
                let selected = state.selected().unwrap_or(0);
                let code = code.clone();
                self.modals.pop();
                if selected == 0 {
                    // Board flow
                    let boards = self.config.boards.clone();
                    if boards.is_empty() {
                        self.toast = Some(Toast::error(
                            "No boards yet. Log in on the Settings tab first.",
                        ));
                        return;
                    }
                    let mut s = ListState::default();
                    s.select(Some(0));
                    self.modals.push(Modal::AddProjectPickBoard {
                        code,
                        options: boards,
                        state: s,
                    });
                } else {
                    // Clock flow
                    let options = clock_options_for(&self.config, &code);
                    if options.is_empty() {
                        self.toast = Some(Toast::error(
                            "No clocks yet. Log in on the Settings tab first.",
                        ));
                        return;
                    }
                    let mut s = ListState::default();
                    s.select(Some(0));
                    self.modals.push(Modal::AddProjectPickClock {
                        code,
                        options,
                        state: s,
                    });
                }
            }
            _ => {
                scroll_list::handle_key(state, key, len);
            }
        }
    }

    fn handle_add_project_pick_board_key(&mut self, key: KeyEvent) {
        let Some(Modal::AddProjectPickBoard {
            code,
            options,
            state,
        }) = self.modals.last_mut()
        else {
            return;
        };
        let len = options.len();
        match key.code {
            KeyCode::Esc => {
                self.modals.pop();
            }
            KeyCode::Enter => {
                if len == 0 {
                    return;
                }
                let idx = state.selected().unwrap_or(0).min(len - 1);
                let board_id = options[idx].id.clone();
                let code = code.clone();
                self.modals.pop();
                self.modals.push(Modal::AddProjectSearchQuery {
                    code,
                    board_id,
                    input: Input::default(),
                });
            }
            _ => {
                scroll_list::handle_key(state, key, len);
            }
        }
    }

    fn handle_add_project_pick_clock_key(&mut self, key: KeyEvent) {
        let Some(Modal::AddProjectPickClock {
            code,
            options,
            state,
        }) = self.modals.last_mut()
        else {
            return;
        };
        let len = options.len();
        match key.code {
            KeyCode::Esc => {
                self.modals.pop();
            }
            KeyCode::Enter => {
                if len == 0 {
                    return;
                }
                let idx = state.selected().unwrap_or(0).min(len - 1);
                let clock_choice = match &options[idx] {
                    ClockOption::Existing(id) => ClockChoice::Existing(id.clone()),
                    ClockOption::Derive { board_id } => {
                        ClockChoice::DeriveFromBoard(board_id.clone())
                    }
                };
                let code = code.clone();
                self.modals.pop();
                let req_id = self.issue_req(InflightKind::AddProject);
                self.send(ServiceCommand::AddProjectClock {
                    req_id,
                    code,
                    clock_choice,
                });
            }
            _ => {
                scroll_list::handle_key(state, key, len);
            }
        }
    }

    fn handle_add_project_search_query_key(&mut self, key: KeyEvent) {
        let Some(Modal::AddProjectSearchQuery {
            code,
            board_id,
            input,
        }) = self.modals.last_mut()
        else {
            return;
        };
        match key.code {
            KeyCode::Esc => {
                self.modals.pop();
            }
            KeyCode::Enter => {
                let query = input.value().to_string();
                let code = code.clone();
                let board_id = board_id.clone();
                self.modals.pop();
                let req_id = self.issue_req(InflightKind::SearchProjects);
                let mut s = ListState::default();
                s.select(Some(0));
                self.modals.push(Modal::AddProjectSearchResults {
                    code,
                    board_id: board_id.clone(),
                    results: Vec::new(),
                    state: s,
                    loading: true,
                    req_id,
                });
                self.send(ServiceCommand::SearchProjects {
                    req_id,
                    board_id,
                    query,
                });
            }
            _ => {
                text_input::handle_key(input, key);
            }
        }
    }

    fn handle_add_project_search_results_key(&mut self, key: KeyEvent) {
        let Some(Modal::AddProjectSearchResults {
            code,
            board_id,
            results,
            state,
            req_id,
            ..
        }) = self.modals.last_mut()
        else {
            return;
        };
        let len = results.len();
        match key.code {
            KeyCode::Esc => {
                let stale = *req_id;
                self.modals.pop();
                self.cancel_inflight(stale);
            }
            KeyCode::Enter => {
                if len == 0 {
                    return;
                }
                let idx = state.selected().unwrap_or(0).min(len - 1);
                let remote = results[idx].clone();
                let code = code.clone();
                let board_id = board_id.clone();
                self.modals.pop();
                let req_id = self.issue_req(InflightKind::AddProject);
                self.send(ServiceCommand::AddProjectBoard {
                    req_id,
                    code,
                    board_id,
                    remote,
                });
            }
            _ => {
                scroll_list::handle_key(state, key, len);
            }
        }
    }

    fn handle_pick_integration_key(&mut self, key: KeyEvent) {
        let Some(Modal::PickIntegrationToRemove {
            code,
            options,
            state,
        }) = self.modals.last_mut()
        else {
            return;
        };
        let len = options.len();
        match key.code {
            KeyCode::Esc => {
                self.modals.pop();
            }
            KeyCode::Enter => {
                if len == 0 {
                    return;
                }
                let idx = state.selected().unwrap_or(0).min(len - 1);
                let picked = options[idx].clone();
                let code = code.clone();
                self.modals.pop();
                let confirm = build_unlink_confirm(code, picked, &self.pending);
                self.modals.push(Modal::Confirm(confirm));
            }
            _ => {
                scroll_list::handle_key(state, key, len);
            }
        }
    }

    fn run_confirm_action(&mut self, action: ConfirmAction) {
        match action {
            ConfirmAction::RemovePending(idx) => {
                if self.queue_is_busy() {
                    return;
                }
                let req_id = self.issue_req(InflightKind::RemovePending);
                self.send(ServiceCommand::RemovePending { req_id, idx });
            }
            ConfirmAction::PushPending(date) => {
                if self.queue_is_busy() {
                    return;
                }
                let req_id = self.issue_req(InflightKind::PushPending);
                self.send(ServiceCommand::PushPending { req_id, date });
            }
            ConfirmAction::RemoveProjectIntegration { code, kind, id } => {
                let req_id = self.issue_req(InflightKind::RemoveProjectIntegration);
                self.send(ServiceCommand::RemoveProjectIntegration {
                    req_id,
                    code,
                    kind,
                    target_id: id,
                });
            }
            ConfirmAction::LogoutBoard(id) => {
                let req_id = self.issue_req(InflightKind::AuthLogout);
                self.send(ServiceCommand::AuthLogoutBoard { req_id, id });
            }
            ConfirmAction::LogoutClock(id) => {
                let req_id = self.issue_req(InflightKind::AuthLogout);
                self.send(ServiceCommand::AuthLogoutClock { req_id, id });
            }
        }
    }

    fn dispatch_action(&mut self, action: Action) {
        // An old message would cover the dialog this may open.
        self.toast = None;
        match action {
            Action::Quit => self.quit(),
            Action::Help => self.modals.push(Modal::Help),
            Action::NextTab => self.tab = self.tab.next(),
            Action::PrevTab => self.tab = self.tab.prev(),
            Action::JumpTab(t) => self.tab = t,
            Action::Refresh => self.kickoff_summary_fetch(),
            Action::StartSession => self.open_start_session(),
            Action::ContinueLast => self.continue_last(),
            Action::StopSession => self.open_stop_session(),
            Action::PickDate => self.modals.push(Modal::DatePicker {
                state: DatePickerState::new(self.active_date),
                session_running: self.session.is_some(),
            }),
            Action::PrevDay => self.step_date(self.active_date - Duration::days(1)),
            Action::NextDay => self.step_date(self.active_date + Duration::days(1)),
            Action::Today => self.step_date(Local::now().date_naive()),
            Action::PushDay => {
                let date = match self.tab {
                    Tab::Pending => self.selected_entry().map(|e| e.date),
                    _ => Some(self.active_date),
                };
                match date {
                    Some(d) => self.open_confirm_push(Some(d)),
                    None => self.toast = Some(Toast::info("Nothing to push.")),
                }
            }
            Action::PushAll => self.open_confirm_push(None),
            Action::PendingEdit => self.open_edit_pending(),
            Action::PendingRemove => self.open_confirm_remove_pending(),
            Action::ProjectsAdd => {
                self.modals.push(Modal::AddProjectCode {
                    input: Input::default(),
                    error: None,
                });
            }
            Action::ProjectsRemove => self.open_pick_integration(),
            Action::SettingsAdd => self.open_settings_add(),
            Action::SettingsRemove => self.open_settings_logout(),
            Action::SettingsFocusBoards => {
                self.settings_ui.focus = SettingsFocus::Boards;
            }
            Action::SettingsFocusClocks => {
                self.settings_ui.focus = SettingsFocus::Clocks;
            }
        }
    }

    /// The session is on disk and keeps running, so quitting needs no question. A push is
    /// different: stopping halfway leaves worklogs klock has no record of.
    fn quit(&mut self) {
        if self.is_inflight(InflightKind::PushPending) {
            self.toast = Some(Toast::warn(
                "A push is still running. Wait for it, or press Ctrl-c to quit anyway.",
            ));
        } else {
            self.should_quit = true;
        }
    }

    fn open_settings_add(&mut self) {
        let mut s = ListState::default();
        s.select(Some(0));
        match self.settings_ui.focus {
            SettingsFocus::Boards => {
                self.modals.push(Modal::AuthBoardPlatform { state: s });
            }
            SettingsFocus::Clocks => {
                self.modals.push(Modal::AuthClockPlatform { state: s });
            }
        }
    }

    fn open_settings_logout(&mut self) {
        let picked = match self.settings_ui.focus {
            SettingsFocus::Boards => self
                .settings_ui
                .board_state
                .selected()
                .and_then(|i| self.config.boards.get(i))
                .map(|b| (&b.id, &b.email, ConfirmAction::LogoutBoard(b.id.clone()))),
            SettingsFocus::Clocks => self
                .settings_ui
                .clock_state
                .selected()
                .and_then(|i| self.config.clocks.get(i))
                .map(|c| (&c.id, &c.email, ConfirmAction::LogoutClock(c.id.clone()))),
        };
        let Some((id, email, on_confirm)) = picked else {
            return;
        };
        let mut body = vec![MessageLine::new(
            LineKind::Normal,
            format!("Removes {email} from the config and its token from the keyring, and unlinks it from every project."),
        )];
        if matches!(on_confirm, ConfirmAction::LogoutClock(_)) {
            let affected = pending_affected_by_clock_unlink(&self.pending, id);
            if !affected.is_empty() {
                body.push(MessageLine::new(
                    LineKind::Warn,
                    format!(
                        "{} still queued for it can't be pushed there afterwards.",
                        count(affected.len(), "entry", "entries")
                    ),
                ));
            }
        }
        let confirm = Confirm {
            title: format!("Log out of {id}?"),
            body,
            tone: Tone::Danger,
            verb: "log out",
            enter_confirms: false,
            on_confirm,
        };
        self.modals.push(Modal::Confirm(confirm));
    }

    /// False, with a toast, when a session is running or about to.
    fn can_start(&mut self) -> bool {
        if self.session.is_some() || self.is_inflight(InflightKind::StartSession) {
            self.toast = Some(Toast::warn(
                "A session is already running. Press x to stop it first.",
            ));
            return false;
        }
        true
    }

    fn open_start_session(&mut self) {
        if !self.can_start() {
            return;
        }
        match self.config.projects.as_slice() {
            [] => {
                self.toast = Some(Toast::error(
                    "No projects yet. Link one on the Projects tab (3).",
                ));
            }
            [only] => {
                let code = only.code.clone();
                self.open_task_picker(code);
            }
            _ => self.modals.push(Modal::PickProject {
                state: first_selected(),
            }),
        }
    }

    fn continue_last(&mut self) {
        if !self.can_start() || self.is_inflight(InflightKind::FindLastTask) {
            return;
        }
        let req_id = self.issue_req(InflightKind::FindLastTask);
        self.send(ServiceCommand::FindLastTask { req_id });
    }

    fn on_last_task(&mut self, last: Option<(String, RemoteTask)>) {
        // Something else was opened while the files were read: leave it alone.
        if !self.modals.is_empty() || self.session.is_some() {
            return;
        }
        let Some((project_code, task)) = last else {
            self.toast = Some(Toast::info("Nothing to continue yet. Press s to start."));
            return;
        };
        if let Some(board_id) = self.board_for(&project_code) {
            self.open_start_form(SessionDraft {
                project_code,
                board_id,
                task,
            });
        }
    }

    fn open_stop_session(&mut self) {
        if self.session.is_none() {
            self.toast = Some(Toast::info("No session is running."));
            return;
        }
        if self.queue_is_busy() {
            return;
        }
        self.modals.push(Modal::StopForm {
            input: Input::default(),
            error: None,
        });
    }

    fn open_edit_pending(&mut self) {
        let Some(entry) = self.selected_entry() else {
            return;
        };
        if !entry.pushed_clock_ids.is_empty() {
            let msg = format!(
                "#{} is already on {}, so it can't be edited here. Press p to finish the push, or d to remove it.",
                entry.idx,
                entry.pushed_clock_ids.join(", ")
            );
            self.toast = Some(Toast::warn(msg));
            return;
        }
        let initial_hours = edit::hours_field(entry.hours);
        let initial_start = entry.start_time.clone().unwrap_or_default();
        let initial_end = entry.end_time.clone().unwrap_or_default();
        let modal = EditPending {
            idx: entry.idx,
            task_label: format!("[{}] {}", task_key(entry), entry.task_title),
            date: entry.date,
            current: Times {
                start: entry.start_time.clone(),
                end: entry.end_time.clone(),
                hours: entry.hours,
            },
            fields: PendingEditDraft {
                hours: Input::new(initial_hours.clone()),
                start: Input::new(initial_start.clone()),
                end: Input::new(initial_end.clone()),
                description: Input::new(entry.description.clone()),
                initial_hours,
                initial_start,
                initial_end,
            },
            focus: EditPendingFocus::Start,
        };
        self.modals.push(Modal::EditPending(Box::new(modal)));
    }

    fn open_confirm_remove_pending(&mut self) {
        let Some(entry) = self.selected_entry() else {
            return;
        };
        let mut body = vec![
            MessageLine::new(
                LineKind::Normal,
                format!("[{}] {}", task_key(entry), entry.task_title),
            ),
            MessageLine::new(
                LineKind::Muted,
                format!(
                    "{}, {}, {}",
                    day_label_long(entry.date),
                    span_label(entry),
                    short_minutes(entry_minutes(entry))
                ),
            ),
        ];
        if !entry.pushed_clock_ids.is_empty() {
            body.push(MessageLine::new(
                LineKind::Warn,
                format!(
                    "Already on {}. Removing it here doesn't delete it there.",
                    entry.pushed_clock_ids.join(", ")
                ),
            ));
        }
        let confirm = Confirm {
            title: format!("Remove #{}?", entry.idx),
            body,
            tone: Tone::Danger,
            verb: "remove",
            enter_confirms: false,
            on_confirm: ConfirmAction::RemovePending(entry.idx),
        };
        self.modals.push(Modal::Confirm(confirm));
    }

    /// Asks before pushing one date, or every date with `None`.
    fn open_confirm_push(&mut self, date: Option<NaiveDate>) {
        if self.queue_is_busy() {
            return;
        }
        let days = audit(&self.pending.entries, date);
        if days.is_empty() {
            let msg = match date {
                Some(d) => format!("Nothing queued for {}.", day_label(d)),
                None => "Nothing to push.".to_string(),
            };
            self.toast = Some(Toast::info(msg));
            return;
        }
        let mut body = Vec::new();
        let mut warned = false;
        for day in &days {
            body.push(MessageLine::new(
                LineKind::Normal,
                format!(
                    "{}: {}, {}, to {}",
                    day_label_long(day.date),
                    count(day.entries.len(), "entry", "entries"),
                    short_minutes(day.total_minutes),
                    clocks_of(&day.entries).join(", ")
                ),
            ));
            for note in day.notes.iter().filter(|n| n.is_warning()) {
                warned = true;
                body.push(MessageLine::new(LineKind::Warn, note_text(note)));
            }
        }
        let title = match date {
            Some(d) => format!("Push {}?", day_label(d)),
            None => "Push every day?".to_string(),
        };
        let confirm = Confirm {
            title,
            body,
            tone: if warned { Tone::Warning } else { Tone::Normal },
            verb: "push",
            enter_confirms: true,
            on_confirm: ConfirmAction::PushPending(date),
        };
        self.modals.push(Modal::Confirm(confirm));
    }

    fn open_pick_integration(&mut self) {
        if self.config.projects.is_empty() {
            return;
        }
        let idx = self
            .projects
            .list_state
            .selected()
            .unwrap_or(0)
            .min(self.config.projects.len() - 1);
        let project = &self.config.projects[idx];
        let mut options: Vec<IntegrationRef> = Vec::new();
        for bid in &project.board_ids {
            let label = self
                .config
                .boards
                .iter()
                .find(|b| &b.id == bid)
                .map(|b| format!("{}  {}", b.id, b.email))
                .unwrap_or_else(|| format!("{} (missing)", bid));
            options.push(IntegrationRef {
                kind: IntegrationKind::Board,
                id: bid.clone(),
                label,
            });
        }
        for cid in &project.clock_ids {
            let label = self
                .config
                .clocks
                .iter()
                .find(|c| &c.id == cid)
                .map(|c| format!("{}  {}", c.id, c.email))
                .unwrap_or_else(|| format!("{} (missing)", cid));
            options.push(IntegrationRef {
                kind: IntegrationKind::Clock,
                id: cid.clone(),
                label,
            });
        }
        if options.is_empty() {
            self.toast = Some(Toast::info("No integrations linked to this project."));
            return;
        }
        let mut s = ListState::default();
        s.select(Some(0));
        self.modals.push(Modal::PickIntegrationToRemove {
            code: project.code.clone(),
            options,
            state: s,
        });
    }

    fn on_service(&mut self, msg: ServiceResult) {
        let req_id = service_req_id(&msg);
        if self.inflight.remove(&req_id).is_none() {
            return; // stale
        }
        match msg {
            ServiceResult::SummaryReady { rows, .. } => {
                self.today.summary_req = None;
                self.today.summary_rows = rows;
                self.today.last_summary_fetch = Some(std::time::Instant::now());
            }
            ServiceResult::Error { message, .. } => {
                if self.today.summary_req == Some(req_id) {
                    self.today.summary_req = None;
                }
                // The picker shows the error itself, where a toast would cover its keys.
                if let Some(Modal::TaskPicker(p)) = self.modals.last_mut() {
                    if p.req_id == req_id {
                        p.loading = false;
                        p.error = Some(message);
                        return;
                    }
                }
                // A failed search ends in the dialog too, or it would spin forever.
                for modal in &mut self.modals {
                    match modal {
                        Modal::AddProjectSearchResults {
                            req_id: r, loading, ..
                        } if *r == req_id => *loading = false,
                        _ => {}
                    }
                }
                self.toast = Some(Toast::error(message));
            }
            ServiceResult::SessionStarted { session, .. } => {
                let key = session.task_key.as_deref().unwrap_or(&session.task_id);
                self.toast = Some(Toast::success(format!("Tracking {key}")));
                self.session = Some(session);
            }
            ServiceResult::SessionStopped {
                queued_idx,
                hours,
                pending,
                ..
            } => {
                self.session = None;
                self.set_pending(pending);
                self.pending_ui.selected = Some(queued_idx);
                self.toast = Some(Toast::success(format!(
                    "Queued #{queued_idx}, {}",
                    short_minutes(entry_minutes_of(hours))
                )));
            }
            ServiceResult::PendingChanged { store, .. } => {
                self.set_pending(store);
                self.toast = Some(Toast::success("Queue updated"));
                self.refetch_summary();
            }
            ServiceResult::PushReportReady { report, store, .. } => {
                let message = push_report_message(&report, &self.pending);
                self.set_pending(store);
                // Under an open dialog: it shows once that one closes.
                self.modals.insert(0, message);
                self.refetch_summary();
            }
            ServiceResult::ConfigChanged { config, .. } => {
                self.config = config;
                clamp_list_state(&mut self.projects.list_state, self.config.projects.len());
                clamp_list_state(&mut self.settings_ui.board_state, self.config.boards.len());
                clamp_list_state(&mut self.settings_ui.clock_state, self.config.clocks.len());
                // Close any pending AddProject flow since config just changed
                while matches!(
                    self.modals.last(),
                    Some(Modal::AddProjectCode { .. })
                        | Some(Modal::AddProjectKind { .. })
                        | Some(Modal::AddProjectPickBoard { .. })
                        | Some(Modal::AddProjectPickClock { .. })
                        | Some(Modal::AddProjectSearchQuery { .. })
                        | Some(Modal::AddProjectSearchResults { .. })
                        | Some(Modal::PickIntegrationToRemove { .. })
                ) {
                    self.modals.pop();
                }
                self.toast = Some(Toast::success("Saved"));
                // The linked clocks may be different now.
                self.refetch_summary();
            }
            ServiceResult::ActiveDateChanged { date, .. } => {
                self.active_date = date;
                if let Some(s) = &mut self.session {
                    s.active_date = date;
                }
                self.today.summary_rows.clear();
                self.today.last_summary_fetch = None;
                self.refetch_summary();
            }
            ServiceResult::LastTask { last, .. } => self.on_last_task(last),
            ServiceResult::ProjectsFound { req_id, results } => {
                if let Some(Modal::AddProjectSearchResults {
                    req_id: modal_req,
                    results: r,
                    loading,
                    state,
                    ..
                }) = self.modals.last_mut()
                {
                    if *modal_req == req_id {
                        *r = results;
                        *loading = false;
                        if state.selected().is_none() && !r.is_empty() {
                            state.select(Some(0));
                        }
                    }
                }
            }
            ServiceResult::TasksFound { req_id, results } => {
                if let Some(Modal::TaskPicker(p)) = self.modals.last_mut() {
                    if p.req_id == req_id {
                        p.results = results;
                        p.loading = false;
                        p.refilter();
                    }
                }
            }
        }
    }
}

/// The push result: counts, then every entry that needs a look. `before` is the queue as
/// it was, because pushed entries are gone from the new one.
fn push_report_message(report: &PushReport, before: &PendingStore) -> Modal {
    let label = |idx: u32| match before.entries.iter().find(|e| e.idx == idx) {
        Some(e) => format!("#{idx} {}", task_key(e)),
        None => format!("#{idx}"),
    };
    let mut lines = Vec::new();
    if report.fully > 0 {
        lines.push(MessageLine::new(
            LineKind::Ok,
            format!("{} pushed", count(report.fully, "entry", "entries")),
        ));
    }
    for (idx, clock) in &report.already_there {
        lines.push(MessageLine::new(
            LineKind::Muted,
            format!(
                "{} was already on {clock}, so it wasn't posted again.",
                label(*idx)
            ),
        ));
    }
    for (idx, warning) in &report.warnings {
        lines.push(MessageLine::new(
            LineKind::Warn,
            format!("{}: {warning}", label(*idx)),
        ));
    }
    for (idx, error) in &report.errors {
        lines.push(MessageLine::new(
            LineKind::Error,
            format!("{}: {error}", label(*idx)),
        ));
    }
    if report.partial > 0 {
        lines.push(MessageLine::new(
            LineKind::Warn,
            format!(
                "{} still queued. Push again to retry only the clocks that failed.",
                count(report.partial, "entry", "entries")
            ),
        ));
    }
    if lines.is_empty() {
        lines.push(MessageLine::new(LineKind::Muted, "Nothing to push."));
    }
    let (title, tone) = if report.errors.is_empty() {
        ("Push done", Tone::Normal)
    } else {
        ("Push finished with errors", Tone::Danger)
    };
    Modal::Message {
        title: title.into(),
        tone,
        lines,
        scroll: 0,
    }
}

fn field_input_mut(draft: &mut AuthDraft, field: AuthFieldFocus) -> &mut Input {
    match draft {
        AuthDraft::Board {
            base_url,
            email,
            team_id,
            secret,
            ..
        } => match field {
            AuthFieldFocus::BaseUrl => base_url,
            AuthFieldFocus::Email => email,
            AuthFieldFocus::TeamId => team_id,
            AuthFieldFocus::Secret => secret,
        },
        AuthDraft::Clock {
            base_url,
            email,
            secret,
            ..
        } => match field {
            AuthFieldFocus::BaseUrl => base_url,
            AuthFieldFocus::Email => email,
            AuthFieldFocus::Secret => secret,
            AuthFieldFocus::TeamId => base_url,
        },
    }
}

fn next_visible_focus(draft: &AuthDraft, current: AuthFieldFocus, reverse: bool) -> AuthFieldFocus {
    let visible = draft.visible_fields();
    let idx = visible.iter().position(|f| *f == current).unwrap_or(0);
    let new_idx = if reverse {
        (idx + visible.len() - 1) % visible.len()
    } else {
        (idx + 1) % visible.len()
    };
    visible[new_idx]
}

fn submit_auth_form(
    cfg: &AppConfig,
    draft: &AuthDraft,
) -> Result<(ServiceCommand, InflightKind), String> {
    match draft {
        AuthDraft::Board {
            platform,
            base_url,
            email,
            team_id,
            secret,
        } => {
            let base_url = base_url.value().trim().to_string();
            let email = email.value().trim().to_string();
            let team_id_v = team_id.value().trim().to_string();
            let secret = secret.value().to_string();
            if base_url.is_empty() {
                return Err("Base URL is required".into());
            }
            if email.is_empty() {
                return Err("Email is required".into());
            }
            if secret.is_empty() {
                return Err("API token is required".into());
            }
            let team_id = match platform {
                crate::config::models::BoardPlatform::ClickUp => {
                    if team_id_v.is_empty() {
                        return Err("Team ID is required for ClickUp".into());
                    }
                    Some(team_id_v)
                }
                _ => None,
            };
            let bdraft = crate::services::auth::BoardDraft {
                platform: platform.clone(),
                base_url,
                email,
                team_id,
            };
            if crate::services::auth::duplicate_board_exists(cfg, &bdraft) {
                return Err("An integration with this platform/URL/email already exists.".into());
            }
            Ok((
                ServiceCommand::AuthLoginBoard {
                    req_id: 0,
                    draft: bdraft,
                    secret,
                },
                InflightKind::AuthLogin,
            ))
        }
        AuthDraft::Clock {
            platform,
            base_url,
            email,
            secret,
        } => {
            let base_url = base_url.value().trim().to_string();
            let email = email.value().trim().to_string();
            let secret = secret.value().to_string();
            if base_url.is_empty() {
                return Err("Base URL is required".into());
            }
            if email.is_empty() {
                return Err("Email is required".into());
            }
            if secret.is_empty() {
                return Err("API token is required".into());
            }
            let cdraft = crate::services::auth::ClockDraft {
                platform: platform.clone(),
                base_url,
                email,
                workspace_id: None,
            };
            if crate::services::auth::duplicate_clock_exists(cfg, &cdraft) {
                return Err("An integration with this platform/URL/email already exists.".into());
            }
            Ok((
                ServiceCommand::AuthLoginClock {
                    req_id: 0,
                    draft: cdraft,
                    secret,
                },
                InflightKind::AuthLogin,
            ))
        }
    }
}

fn with_req_id(cmd: ServiceCommand, req_id: u64) -> ServiceCommand {
    match cmd {
        ServiceCommand::AuthLoginBoard { draft, secret, .. } => ServiceCommand::AuthLoginBoard {
            req_id,
            draft,
            secret,
        },
        ServiceCommand::AuthLoginClock { draft, secret, .. } => ServiceCommand::AuthLoginClock {
            req_id,
            draft,
            secret,
        },
        other => other,
    }
}

fn build_unlink_confirm(code: String, picked: IntegrationRef, pending: &PendingStore) -> Confirm {
    let mut body = vec![MessageLine::new(LineKind::Normal, picked.label.clone())];
    if picked.kind == IntegrationKind::Clock {
        let affected =
            crate::services::projects::pending_affected_by_clock_unlink(pending, &picked.id);
        if !affected.is_empty() {
            let list: Vec<String> = affected.iter().map(|i| format!("#{i}")).collect();
            body.push(MessageLine::new(
                LineKind::Warn,
                format!(
                    "{} in the queue for this clock: {}",
                    count(affected.len(), "entry", "entries"),
                    list.join(", ")
                ),
            ));
        }
    }
    Confirm {
        title: format!("Unlink {} from {code}?", picked.kind.label()),
        body,
        tone: Tone::Danger,
        verb: "unlink",
        enter_confirms: false,
        on_confirm: ConfirmAction::RemoveProjectIntegration {
            code,
            kind: picked.kind,
            id: picked.id,
        },
    }
}

fn service_req_id(msg: &ServiceResult) -> u64 {
    match msg {
        ServiceResult::SummaryReady { req_id, .. }
        | ServiceResult::SessionStarted { req_id, .. }
        | ServiceResult::SessionStopped { req_id, .. }
        | ServiceResult::PendingChanged { req_id, .. }
        | ServiceResult::PushReportReady { req_id, .. }
        | ServiceResult::ConfigChanged { req_id, .. }
        | ServiceResult::ActiveDateChanged { req_id, .. }
        | ServiceResult::ProjectsFound { req_id, .. }
        | ServiceResult::TasksFound { req_id, .. }
        | ServiceResult::LastTask { req_id, .. }
        | ServiceResult::Error { req_id, .. } => *req_id,
    }
}

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;
