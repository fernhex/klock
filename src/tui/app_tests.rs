//! Drives the app with keys and service results, and renders it to a test terminal.
//! Nothing here touches the disk or the network: commands stay in the channel.

use super::*;
use crate::config::models::{
    BoardConfig, BoardPlatform, ClockConfig, ClockPlatform, ProjectConfig,
};
use crate::services::summary::SummaryRow;
use ratatui::backend::TestBackend;
use ratatui::Terminal;

const SIZES: [(u16, u16); 3] = [(60, 16), (80, 24), (140, 40)];

fn today() -> NaiveDate {
    Local::now().date_naive()
}

fn entry(idx: u32, date: NaiveDate, start: &str, end: &str, hours: f32) -> PendingEntry {
    PendingEntry {
        idx,
        clock_ids: vec!["jira-work".into(), "clockify".into()],
        pushed_clock_ids: Vec::new(),
        clock_id: None,
        project_code: "JP".into(),
        platform_project_name: "Project".into(),
        task_id: format!("1000{idx}"),
        task_key: Some(format!("JP-{idx}")),
        task_title: format!("Title {idx}"),
        description: format!("Title {idx}"),
        date,
        start_time: Some(start.into()),
        end_time: Some(end.into()),
        hours,
    }
}

fn project(code: &str) -> ProjectConfig {
    ProjectConfig {
        code: code.into(),
        board_ids: vec!["board".into()],
        clock_ids: vec!["jira-work".into(), "clockify".into()],
        platform_project_id: "10000".into(),
        platform_project_name: "Project".into(),
    }
}

fn config(projects: &[&str]) -> AppConfig {
    AppConfig {
        boards: vec![BoardConfig {
            id: "board".into(),
            platform: BoardPlatform::Jira,
            base_url: "https://example.invalid".into(),
            email: "me@example.invalid".into(),
            team_id: None,
        }],
        clocks: vec![ClockConfig {
            id: "jira-work".into(),
            platform: ClockPlatform::Jira,
            base_url: "https://example.invalid".into(),
            email: "me@example.invalid".into(),
            workspace_id: None,
        }],
        projects: projects.iter().map(|c| project(c)).collect(),
        ..Default::default()
    }
}

fn session() -> Session {
    Session {
        project_code: "JP".into(),
        task_id: "10009".into(),
        task_key: Some("JP-9".into()),
        task_title: "Running task".into(),
        board_id: "board".into(),
        started_at: Local::now() - Duration::minutes(5),
        start_time_override: None,
        active_date: today(),
    }
}

/// Yesterday: #1. Today: #2 and #3, which overlap by 30 minutes.
fn store() -> PendingStore {
    let yesterday = today() - Duration::days(1);
    PendingStore {
        next_idx: 4,
        entries: vec![
            entry(3, today(), "0930", "1100", 1.5),
            entry(1, yesterday, "0900", "1000", 1.0),
            entry(2, today(), "0900", "1000", 1.0),
        ],
    }
}

type Rx = mpsc::Receiver<ServiceCommand>;

fn app_with(cfg: AppConfig, pending: PendingStore, session: Option<Session>) -> (App, Rx) {
    let (tx, rx) = mpsc::channel(64);
    (App::new(tx, cfg, pending, session, today()), rx)
}

fn app() -> (App, Rx) {
    app_with(config(&["JP"]), store(), None)
}

fn press(app: &mut App, code: KeyCode) {
    app.on_event(Event::Key(KeyEvent::new(code, KeyModifiers::NONE)));
}

fn keys(app: &mut App, text: &str) {
    for c in text.chars() {
        press(app, KeyCode::Char(c));
    }
}

fn render(app: &mut App, (w, h): (u16, u16)) -> String {
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    term.draw(|f| crate::tui::draw::draw(f, app)).unwrap();
    let buf = term.backend().buffer().clone();
    let mut out = String::new();
    for y in 0..h {
        for x in 0..w {
            out.push_str(buf[(x, y)].symbol());
        }
        out.push('\n');
    }
    out
}

/// Renders at every size and checks the text shows at each.
fn assert_shows(app: &mut App, texts: &[&str]) {
    for size in SIZES {
        let screen = render(app, size);
        for t in texts {
            assert!(screen.contains(t), "{t:?} missing at {size:?}:\n{screen}");
        }
    }
}

fn tasks(n: u32) -> Vec<RemoteTask> {
    (1..=n)
        .map(|i| RemoteTask {
            id: i.to_string(),
            key: format!("JP-{i}"),
            title: format!("Ticket {i}"),
            status: "To Do".into(),
        })
        .collect()
}

/// Opens the picker with `s` and answers its first search.
fn open_picker(app: &mut App, rx: &mut Rx) {
    keys(app, "s");
    answer_search(app, rx, "", tasks(3));
}

fn answer_search(app: &mut App, rx: &mut Rx, expected: &str, results: Vec<RemoteTask>) {
    let Ok(ServiceCommand::SearchTasks { req_id, query, .. }) = rx.try_recv() else {
        panic!("no search sent");
    };
    assert_eq!(query, expected);
    app.on_event(Event::Service(ServiceResult::TasksFound {
        req_id,
        results,
    }));
}

// Rendering

#[test]
fn every_tab_renders_at_every_size() {
    for running in [None, Some(session())] {
        let (mut app, _rx) = app_with(config(&["JP", "AB"]), store(), running);
        app.today.summary_rows = vec![
            SummaryRow {
                clock_id: "jira-work".into(),
                project_codes: vec!["JP".into()],
                hours: Ok(3.5),
            },
            SummaryRow {
                clock_id: "clockify".into(),
                project_codes: vec!["JP".into()],
                hours: Err("401".into()),
            },
        ];
        assert_shows(
            &mut app,
            &["klock", "Pending 3", "Session", "2 entries", "help", "quit"],
        );
        app.tab = Tab::Pending;
        assert_shows(&mut app, &["#1", "yesterday", "queued", "09:00-10:00"]);
        app.tab = Tab::Projects;
        assert_shows(&mut app, &["JP", "AB", "Boards", "Clocks"]);
        app.tab = Tab::Settings;
        assert_shows(&mut app, &["board", "jira-work", "Jira worklog"]);
    }
}

#[test]
fn empty_app_renders_and_says_what_to_do() {
    let (mut app, _rx) = app_with(AppConfig::default(), PendingStore::default(), None);
    assert_shows(&mut app, &["Nothing running", "start a ticket"]);
    app.tab = Tab::Pending;
    assert_shows(&mut app, &["The queue is empty"]);
    app.tab = Tab::Projects;
    assert_shows(&mut app, &["Log in to a board first"]);
    app.tab = Tab::Settings;
    assert_shows(&mut app, &["None yet", "log in"]);
}

#[test]
fn today_shows_totals_overlaps_and_clocks() {
    let (mut app, _rx) = app();
    app.today.summary_rows = vec![SummaryRow {
        clock_id: "jira-work".into(),
        project_codes: vec!["JP".into()],
        hours: Ok(3.5),
    }];
    let screen = render(&mut app, (80, 24));
    for t in [
        "2h 30m",
        "#3 overlaps #2 by 30m",
        "3h 30m logged",
        "+2h 30m",
        "overlap",
    ] {
        assert!(screen.contains(t), "{t:?} missing:\n{screen}");
    }
}

#[test]
fn running_session_shows_in_card_and_header() {
    let (mut app, _rx) = app_with(config(&["JP"]), store(), Some(session()));
    let screen = render(&mut app, (80, 24));
    assert!(screen.contains("● JP-9 0:05:0"), "{screen}");
    assert!(screen.contains("Running task"), "{screen}");
}

#[test]
fn wide_pending_tab_has_a_detail_pane() {
    let (mut app, _rx) = app();
    app.tab = Tab::Pending;
    assert!(render(&mut app, (140, 40)).contains("Description"));
    assert!(!render(&mut app, (80, 24)).contains("Description"));
}

#[test]
fn tiny_terminals_get_a_message() {
    let (mut app, _rx) = app();
    for size in [(59, 30), (100, 15), (20, 3), (1, 1)] {
        render(&mut app, size);
    }
    assert!(render(&mut app, (59, 30)).contains("Terminal too small"));
}

#[test]
fn every_dialog_renders_at_every_size() {
    let list = first_selected;
    let draft = SessionDraft {
        project_code: "JP".into(),
        board_id: "board".into(),
        task: tasks(1).remove(0),
    };
    let dialogs = vec![
        (Modal::Help, "Everywhere"),
        (
            Modal::AddProjectCode {
                input: Input::default(),
                error: Some("Type a project code.".into()),
            },
            "Type a project code.",
        ),
        (
            Modal::AddProjectKind {
                code: "JP".into(),
                state: list(),
            },
            "Clock: where time is logged",
        ),
        (
            Modal::AddProjectPickBoard {
                code: "JP".into(),
                options: config(&[]).boards,
                state: list(),
            },
            "▸ board",
        ),
        (
            Modal::AddProjectPickClock {
                code: "JP".into(),
                options: vec![ClockOption::Derive {
                    board_id: "board".into(),
                }],
                state: list(),
            },
            "+ Jira worklog",
        ),
        (
            Modal::AddProjectSearchQuery {
                code: "JP".into(),
                board_id: "board".into(),
                input: Input::default(),
            },
            "blank lists all",
        ),
        (
            Modal::AddProjectSearchResults {
                code: "JP".into(),
                board_id: "board".into(),
                results: Vec::new(),
                state: list(),
                loading: true,
                req_id: 1,
            },
            "Searching the board",
        ),
        (
            Modal::AddProjectSearchResults {
                code: "JP".into(),
                board_id: "board".into(),
                results: Vec::new(),
                state: list(),
                loading: false,
                req_id: 1,
            },
            "Nothing found.",
        ),
        (
            Modal::PickIntegrationToRemove {
                code: "JP".into(),
                options: vec![IntegrationRef {
                    kind: IntegrationKind::Board,
                    id: "board".into(),
                    label: "board-label".into(),
                }],
                state: list(),
            },
            "board-label",
        ),
        (Modal::PickProject { state: list() }, "pick a project"),
        (
            Modal::StartForm {
                draft,
                start: Input::default(),
                error: None,
            },
            "Starts at",
        ),
        (
            Modal::StopForm {
                input: Input::default(),
                error: None,
            },
            "Queues",
        ),
        (Modal::AuthBoardPlatform { state: list() }, "ClickUp"),
        (Modal::AuthClockPlatform { state: list() }, "Clockify"),
        (
            Modal::AuthLoginForm {
                draft: AuthDraft::board(BoardPlatform::ClickUp),
                focus: AuthFieldFocus::TeamId,
                error: Some("Email is required".into()),
            },
            "Email is required",
        ),
        (
            Modal::DatePicker {
                state: DatePickerState::new(today()),
                session_running: true,
            },
            "moves to this day too",
        ),
    ];
    let (mut app, _rx) = app_with(config(&["JP"]), store(), Some(session()));
    for (modal, text) in dialogs {
        app.modals = vec![modal];
        for size in SIZES {
            let screen = render(&mut app, size);
            // The help for a tab is longer than the smallest screen.
            if matches!(app.modals[0], Modal::Help) && size.1 < 24 {
                continue;
            }
            assert!(
                screen.contains(text),
                "{text:?} missing at {size:?}:\n{screen}"
            );
        }
    }
}

#[test]
fn secrets_are_never_drawn() {
    let (mut app, _rx) = app();
    let mut draft = AuthDraft::board(BoardPlatform::Jira);
    *field_input_mut(&mut draft, AuthFieldFocus::Secret) = Input::new("hunter2".into());
    app.modals = vec![Modal::AuthLoginForm {
        draft,
        focus: AuthFieldFocus::Secret,
        error: None,
    }];
    let screen = render(&mut app, (80, 24));
    assert!(!screen.contains("hunter2"));
    assert!(screen.contains("•••••••"));
}

// Start, continue and stop

#[test]
fn single_project_goes_straight_to_the_ticket_picker() {
    let (mut app, mut rx) = app();
    open_picker(&mut app, &mut rx);
    assert_shows(&mut app, &["JP-1", "3 of 3 your open tickets"]);
}

#[test]
fn several_projects_ask_which_one() {
    let (mut app, mut rx) = app_with(config(&["JP", "AB"]), store(), None);
    keys(&mut app, "s");
    assert!(matches!(app.modals.last(), Some(Modal::PickProject { .. })));
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Enter);
    let Ok(ServiceCommand::SearchTasks { project_code, .. }) = rx.try_recv() else {
        panic!("no search sent");
    };
    assert_eq!(project_code, "AB");
}

#[test]
fn picker_filters_then_searches_the_board() {
    let (mut app, mut rx) = app();
    open_picker(&mut app, &mut rx);
    keys(&mut app, "ticket 2");
    assert_shows(&mut app, &["1 of 3"]);

    // No match: Enter searches, and results stay even if they don't contain the words.
    keys(&mut app, " login");
    assert_shows(&mut app, &["Press Enter to search the board"]);
    press(&mut app, KeyCode::Enter);
    answer_search(&mut app, &mut rx, "ticket 2 login", tasks(2));
    assert_shows(&mut app, &["2 of 2"]);
}

#[test]
fn enter_twice_starts_the_picked_ticket_now() {
    let (mut app, mut rx) = app();
    open_picker(&mut app, &mut rx);
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Enter);
    let Ok(ServiceCommand::StartSession { session, .. }) = rx.try_recv() else {
        panic!("no start sent");
    };
    assert_eq!(session.task_key.as_deref(), Some("JP-2"));
    assert_eq!(session.active_date, today());
    assert!(app.modals.is_empty());
}

#[test]
fn bad_start_time_keeps_the_form_open() {
    let (mut app, mut rx) = app();
    open_picker(&mut app, &mut rx);
    press(&mut app, KeyCode::Enter);
    keys(&mut app, "99");
    press(&mut app, KeyCode::Enter);
    assert!(rx.try_recv().is_err());
    assert_shows(&mut app, &["Use HHMM"]);
}

#[test]
fn failed_search_shows_why_and_enter_retries() {
    let (mut app, mut rx) = app();
    keys(&mut app, "s");
    let Ok(ServiceCommand::SearchTasks { req_id, .. }) = rx.try_recv() else {
        panic!("no search sent");
    };
    let message = "offline".into();
    app.on_event(Event::Service(ServiceResult::Error { req_id, message }));
    assert_shows(&mut app, &["offline", "Enter to try again"]);
    press(&mut app, KeyCode::Enter);
    answer_search(&mut app, &mut rx, "", tasks(1));
    assert_shows(&mut app, &["1 of 1"]);
}

#[test]
fn continue_reopens_the_last_ticket() {
    let (mut app, mut rx) = app();
    keys(&mut app, "c");
    let Ok(ServiceCommand::FindLastTask { req_id }) = rx.try_recv() else {
        panic!("no lookup sent");
    };
    let last = Some(("JP".to_string(), tasks(1).remove(0)));
    app.on_event(Event::Service(ServiceResult::LastTask { req_id, last }));
    assert!(
        matches!(app.modals.last(), Some(Modal::StartForm { draft, .. }) if draft.task.key == "JP-1")
    );
}

#[test]
fn stop_sends_the_typed_time_and_rejects_a_zero_length_one() {
    let mut s = session();
    s.start_time_override = Some("0000".into());
    let (mut app, mut rx) = app_with(config(&["JP"]), store(), Some(s));
    keys(&mut app, "x0000");
    press(&mut app, KeyCode::Enter);
    assert!(rx.try_recv().is_err());
    assert_eq!(app.modals.len(), 1);

    for _ in 0..4 {
        press(&mut app, KeyCode::Backspace);
    }
    keys(&mut app, "0100");
    press(&mut app, KeyCode::Enter);
    assert!(matches!(
        rx.try_recv(),
        Ok(ServiceCommand::StopSession { stop_time, .. }) if stop_time == "0100"
    ));
}

#[test]
fn quit_with_a_running_session_needs_no_question() {
    let (mut app, _rx) = app_with(config(&["JP"]), store(), Some(session()));
    keys(&mut app, "q");
    assert!(!app.is_running());
}

// Dates and logged time

#[test]
fn day_keys_are_refused_while_tracking() {
    let (mut app, mut rx) = app_with(config(&["JP"]), store(), Some(session()));
    keys(&mut app, "[");
    assert!(rx.try_recv().is_err());
    assert!(app.toast.is_some());

    app.session = None;
    keys(&mut app, "[");
    let yesterday = today() - Duration::days(1);
    assert!(matches!(
        rx.try_recv(),
        Ok(ServiceCommand::SetActiveDate { date, .. }) if date == yesterday
    ));
}

#[test]
fn date_change_drops_the_summary_of_the_old_date() {
    let (mut app, mut rx) = app();
    app.kickoff_summary_fetch();
    let Ok(ServiceCommand::FetchSummary { req_id: old, .. }) = rx.try_recv() else {
        panic!("no fetch sent");
    };
    keys(&mut app, "[");
    let Ok(ServiceCommand::SetActiveDate { req_id, date }) = rx.try_recv() else {
        panic!("no date change sent");
    };
    app.on_event(Event::Service(ServiceResult::ActiveDateChanged {
        req_id,
        date,
    }));
    let Ok(ServiceCommand::FetchSummary {
        req_id: new,
        date: d,
    }) = rx.try_recv()
    else {
        panic!("no new fetch sent");
    };
    assert_eq!(d, date);

    let row = |id: &str| SummaryRow {
        clock_id: id.into(),
        project_codes: Vec::new(),
        hours: Ok(1.0),
    };
    let rows = vec![row("old")];
    app.on_event(Event::Service(ServiceResult::SummaryReady {
        req_id: old,
        rows,
    }));
    assert!(app.today.summary_rows.is_empty() && app.today.loading());
    let rows = vec![row("new")];
    app.on_event(Event::Service(ServiceResult::SummaryReady {
        req_id: new,
        rows,
    }));
    assert_eq!(app.today.summary_rows[0].clock_id, "new");
    assert!(!app.today.loading());
}

#[test]
fn unrelated_error_keeps_the_summary_loading() {
    let (mut app, _rx) = app();
    app.kickoff_summary_fetch();
    let req_id = app.issue_req(InflightKind::EditPending);
    let message = "no".into();
    app.on_event(Event::Service(ServiceResult::Error { req_id, message }));
    assert!(app.today.loading());
}

// The queue

#[test]
fn selection_follows_the_display_order() {
    let (mut app, _rx) = app();
    app.tab = Tab::Pending;
    // Starts on today's first entry; the queue file order is 3, 1, 2.
    assert_eq!(app.pending_ui.selected, Some(2));
    press(&mut app, KeyCode::Down);
    assert_eq!(app.pending_ui.selected, Some(3));
    keys(&mut app, "g");
    assert_eq!(app.pending_ui.selected, Some(1));
}

#[test]
fn selection_moves_to_the_next_entry_after_a_removal() {
    let (mut app, _rx) = app();
    let mut left = store();
    left.entries.retain(|e| e.idx != 2);
    app.set_pending(left);
    assert_eq!(app.pending_ui.selected, Some(3));
    app.set_pending(PendingStore::default());
    assert_eq!(app.pending_ui.selected, None);
}

#[test]
fn remove_needs_y_not_enter() {
    let (mut app, mut rx) = app();
    app.tab = Tab::Pending;
    keys(&mut app, "d");
    press(&mut app, KeyCode::Enter);
    assert!(rx.try_recv().is_err());
    assert_eq!(app.modals.len(), 1);
    keys(&mut app, "y");
    assert!(matches!(
        rx.try_recv(),
        Ok(ServiceCommand::RemovePending { idx: 2, .. })
    ));
}

#[test]
fn push_day_uses_the_selected_day_and_shows_warnings() {
    let (mut app, mut rx) = app();
    app.tab = Tab::Pending;
    keys(&mut app, "p");
    assert_shows(&mut app, &["2 entries", "#3 overlaps #2"]);
    press(&mut app, KeyCode::Esc);

    keys(&mut app, "gp");
    press(&mut app, KeyCode::Enter);
    let yesterday = today() - Duration::days(1);
    assert!(matches!(
        rx.try_recv(),
        Ok(ServiceCommand::PushPending { date: Some(d), .. }) if d == yesterday
    ));
}

#[test]
fn push_all_sends_no_date() {
    let (mut app, mut rx) = app();
    app.tab = Tab::Pending;
    keys(&mut app, "P");
    press(&mut app, KeyCode::Enter);
    assert!(matches!(
        rx.try_recv(),
        Ok(ServiceCommand::PushPending { date: None, .. })
    ));
}

#[test]
fn queue_changes_and_quit_wait_for_a_running_push() {
    let (mut app, mut rx) = app_with(config(&["JP"]), store(), Some(session()));
    app.tab = Tab::Pending;
    keys(&mut app, "P");
    press(&mut app, KeyCode::Enter);
    assert!(rx.try_recv().is_ok());

    keys(&mut app, "P");
    keys(&mut app, "x");
    assert!(app.modals.is_empty());
    keys(&mut app, "dy");
    assert!(rx.try_recv().is_err());
    keys(&mut app, "q");
    assert!(app.is_running());
}

#[test]
fn push_report_lists_every_error_under_an_open_dialog() {
    let (mut app, _rx) = app();
    let req_id = app.issue_req(InflightKind::PushPending);
    app.modals.push(Modal::Help);
    let mut left = store();
    left.entries.retain(|e| e.idx != 1);
    let report = PushReport {
        fully: 1,
        partial: 2,
        errors: vec![
            (2, "'clockify' failed: 401".into()),
            (3, "'clockify' failed: 500".into()),
        ],
        already_there: vec![(1, "jira-work".into())],
        ..Default::default()
    };
    app.on_event(Event::Service(ServiceResult::PushReportReady {
        req_id,
        report,
        store: left,
    }));
    assert!(matches!(app.modals.last(), Some(Modal::Help)));
    press(&mut app, KeyCode::Esc);
    let screen = render(&mut app, (80, 24));
    for t in [
        "1 entry pushed",
        "#1 JP-1 was already on",
        "#2 JP-2",
        "401",
        "#3 JP-3",
        "500",
    ] {
        assert!(screen.contains(t), "{t:?} missing:\n{screen}");
    }
    assert!(app.today.loading());
}

#[test]
fn edit_previews_and_only_sends_valid_changes() {
    let (mut app, mut rx) = app();
    app.tab = Tab::Pending;
    keys(&mut app, "e");
    press(&mut app, KeyCode::Tab);
    for _ in 0..4 {
        press(&mut app, KeyCode::Backspace);
    }
    keys(&mut app, "25");
    press(&mut app, KeyCode::Enter);
    assert!(rx.try_recv().is_err());

    press(&mut app, KeyCode::Backspace);
    press(&mut app, KeyCode::Backspace);
    keys(&mut app, "1045");
    assert_shows(&mut app, &["09:00-10:45, 1h 45m"]);
    press(&mut app, KeyCode::Enter);
    let Ok(ServiceCommand::EditPending { idx, patch, .. }) = rx.try_recv() else {
        panic!("no edit sent");
    };
    assert_eq!((idx, patch.end.as_deref()), (2, Some("1045")));
    assert!(patch.start.is_none() && patch.hours.is_none());
}

#[test]
fn partly_pushed_entry_says_what_to_do_instead_of_editing() {
    let mut pending = store();
    for e in &mut pending.entries {
        e.pushed_clock_ids = vec!["jira-work".into()];
    }
    let (mut app, _rx) = app_with(config(&["JP"]), pending, None);
    app.tab = Tab::Pending;
    keys(&mut app, "e");
    assert!(app.modals.is_empty());
    assert!(app
        .toast
        .as_ref()
        .unwrap()
        .message
        .contains("finish the push"));
    assert_shows(&mut app, &["1/2"]);
}

#[test]
fn midnight_moves_today_on_but_not_a_picked_day_or_a_session() {
    let tomorrow = today() + Duration::days(1);
    let sent = |app: &mut App, rx: &mut Rx| {
        while rx.try_recv().is_ok() {}
        app.calendar_day = today();
        app.follow_calendar(tomorrow);
        matches!(rx.try_recv(), Ok(ServiceCommand::SetActiveDate { date, .. }) if date == tomorrow)
    };

    let (mut a, mut rx) = app();
    assert!(sent(&mut a, &mut rx));

    let (mut a, mut rx) = app();
    a.active_date = today() - Duration::days(3);
    assert!(!sent(&mut a, &mut rx));

    let (mut a, mut rx) = app();
    a.session = Some(session());
    assert!(!sent(&mut a, &mut rx));
}
