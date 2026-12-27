use chrono::NaiveDate;
use tokio::sync::mpsc;

use crate::boards::RemoteTask;
use crate::config;
use crate::config::models::{HistoryStore, PendingStore};
use crate::services as svc;
use crate::tui::messages::{ServiceCommand, ServiceResult};

pub async fn run(mut rx: mpsc::Receiver<ServiceCommand>, tx: mpsc::Sender<ServiceResult>) {
    while let Some(cmd) = rx.recv().await {
        let tx = tx.clone();
        tokio::spawn(async move {
            let result = handle(cmd).await;
            let _ = tx.send(result).await;
        });
    }
}

async fn handle(cmd: ServiceCommand) -> ServiceResult {
    match cmd {
        ServiceCommand::FetchSummary { req_id, date } => match config::load_config() {
            Ok(cfg) => {
                let rows = svc::summary::fetch_summary(&cfg, date).await;
                ServiceResult::SummaryReady { req_id, rows }
            }
            Err(e) => ServiceResult::Error {
                req_id,
                message: format!("load config: {e}"),
            },
        },
        ServiceCommand::StartSession { req_id, session } => match config::save_session(&session) {
            Ok(()) => ServiceResult::SessionStarted { req_id, session },
            Err(e) => ServiceResult::Error {
                req_id,
                message: format!("save session: {e}"),
            },
        },
        ServiceCommand::StopSession { req_id, stop_time } => stop_session(req_id, stop_time).await,
        ServiceCommand::PushPending { req_id, date } => push_pending(req_id, date).await,
        ServiceCommand::FindLastTask { req_id } => find_last_task(req_id),
        ServiceCommand::EditPending { req_id, idx, patch } => edit_pending(req_id, idx, patch),
        ServiceCommand::RemovePending { req_id, idx } => remove_pending(req_id, idx),
        ServiceCommand::SetActiveDate { req_id, date } => {
            match svc::sessions::set_active_date(date) {
                Ok(()) => ServiceResult::ActiveDateChanged { req_id, date },
                Err(e) => ServiceResult::Error {
                    req_id,
                    message: format!("set date: {e}"),
                },
            }
        }
        ServiceCommand::SearchProjects {
            req_id,
            board_id,
            query,
        } => search_projects(req_id, board_id, query).await,
        ServiceCommand::SearchTasks {
            req_id,
            project_code,
            query,
        } => search_tasks(req_id, project_code, query).await,
        ServiceCommand::AddProjectBoard {
            req_id,
            code,
            board_id,
            remote,
        } => add_project_board(req_id, code, board_id, remote),
        ServiceCommand::AddProjectClock {
            req_id,
            code,
            clock_choice,
        } => add_project_clock(req_id, code, clock_choice),
        ServiceCommand::RemoveProjectIntegration {
            req_id,
            code,
            kind,
            target_id,
        } => remove_project_integration(req_id, code, kind, target_id),
        ServiceCommand::AuthLoginBoard {
            req_id,
            draft,
            secret,
        } => auth_login_board(req_id, draft, secret),
        ServiceCommand::AuthLoginClock {
            req_id,
            draft,
            secret,
        } => auth_login_clock(req_id, draft, secret),
        ServiceCommand::AuthLogoutBoard { req_id, id } => auth_logout_board(req_id, id),
        ServiceCommand::AuthLogoutClock { req_id, id } => auth_logout_clock(req_id, id),
    }
}

async fn stop_session(req_id: u64, stop_time: String) -> ServiceResult {
    let session = match config::load_session() {
        Ok(Some(s)) => s,
        Ok(None) => {
            return ServiceResult::Error {
                req_id,
                message: "no active session".into(),
            }
        }
        Err(e) => {
            return ServiceResult::Error {
                req_id,
                message: format!("load session: {e}"),
            }
        }
    };
    let cfg = match config::load_config() {
        Ok(c) => c,
        Err(e) => {
            return ServiceResult::Error {
                req_id,
                message: format!("load config: {e}"),
            }
        }
    };
    let project = match cfg.projects.iter().find(|p| p.code == session.project_code) {
        Some(p) => p,
        None => {
            return ServiceResult::Error {
                req_id,
                message: format!("project '{}' not found", session.project_code),
            }
        }
    };
    let entry = match svc::sessions::build_pending_entry(&session, project, &stop_time) {
        Ok(e) => e,
        Err(e) => {
            return ServiceResult::Error {
                req_id,
                message: e.to_string(),
            }
        }
    };
    let hours = entry.hours;
    let idx = match config::append_pending(entry) {
        Ok(i) => i,
        Err(e) => {
            return ServiceResult::Error {
                req_id,
                message: format!("queue: {e}"),
            }
        }
    };
    if let Err(e) = config::clear_session() {
        return ServiceResult::Error {
            req_id,
            message: format!("clear session: {e}"),
        };
    }
    match config::load_pending() {
        Ok(pending) => ServiceResult::SessionStopped {
            req_id,
            queued_idx: idx,
            hours,
            pending,
        },
        Err(e) => ServiceResult::Error {
            req_id,
            message: format!("reload pending: {e}"),
        },
    }
}

fn find_last_task(req_id: u64) -> ServiceResult {
    match (config::load_pending(), config::load_history()) {
        (Ok(pending), Ok(history)) => ServiceResult::LastTask {
            req_id,
            last: last_task(&pending, &history),
        },
        (Err(e), _) => ServiceResult::Error {
            req_id,
            message: format!("load pending: {e}"),
        },
        (_, Err(e)) => ServiceResult::Error {
            req_id,
            message: format!("load history: {e}"),
        },
    }
}

/// The ticket of the newest entry, queued or already pushed. Pending numbers only go up,
/// so the highest one is the latest.
fn last_task(pending: &PendingStore, history: &HistoryStore) -> Option<(String, RemoteTask)> {
    let queued = pending.entries.iter().map(|e| {
        (
            e.idx,
            &e.project_code,
            &e.task_id,
            &e.task_key,
            &e.task_title,
        )
    });
    let pushed = history.records.iter().map(|r| {
        (
            r.pending_idx,
            &r.project_code,
            &r.task_id,
            &r.task_key,
            &r.task_title,
        )
    });
    queued
        .chain(pushed)
        .max_by_key(|(idx, ..)| *idx)
        .map(|(_, code, id, key, title)| {
            (
                code.clone(),
                RemoteTask {
                    id: id.clone(),
                    key: key.clone().unwrap_or_else(|| id.clone()),
                    title: title.clone(),
                    status: String::new(),
                },
            )
        })
}

async fn push_pending(req_id: u64, date: Option<NaiveDate>) -> ServiceResult {
    let mut store = match config::load_pending() {
        Ok(s) => s,
        Err(e) => {
            return ServiceResult::Error {
                req_id,
                message: format!("load pending: {e}"),
            }
        }
    };
    let cfg = match config::load_config() {
        Ok(c) => c,
        Err(e) => {
            return ServiceResult::Error {
                req_id,
                message: format!("load config: {e}"),
            }
        }
    };
    let mut history = match config::load_history() {
        Ok(h) => h,
        Err(e) => {
            return ServiceResult::Error {
                req_id,
                message: format!("load history: {e}"),
            }
        }
    };
    let report = svc::pending::push_all(&cfg, &mut store, &mut history, date).await;
    if let Err(e) = config::save_history(&history) {
        return ServiceResult::Error {
            req_id,
            message: format!("save history: {e}"),
        };
    }
    if let Err(e) = config::save_pending(&store) {
        return ServiceResult::Error {
            req_id,
            message: format!("save pending: {e}"),
        };
    }
    ServiceResult::PushReportReady {
        req_id,
        report,
        store,
    }
}

fn edit_pending(
    req_id: u64,
    idx: u32,
    patch: crate::services::pending::PendingPatch,
) -> ServiceResult {
    let mut store = match config::load_pending() {
        Ok(s) => s,
        Err(e) => {
            return ServiceResult::Error {
                req_id,
                message: format!("load pending: {e}"),
            }
        }
    };
    if let Err(e) = svc::pending::apply_patch(&mut store, idx, patch) {
        return ServiceResult::Error {
            req_id,
            message: e.to_string(),
        };
    }
    if let Err(e) = config::save_pending(&store) {
        return ServiceResult::Error {
            req_id,
            message: format!("save pending: {e}"),
        };
    }
    ServiceResult::PendingChanged { req_id, store }
}

fn remove_pending(req_id: u64, idx: u32) -> ServiceResult {
    let mut store = match config::load_pending() {
        Ok(s) => s,
        Err(e) => {
            return ServiceResult::Error {
                req_id,
                message: format!("load pending: {e}"),
            }
        }
    };
    if let Err(e) = svc::pending::remove(&mut store, idx) {
        return ServiceResult::Error {
            req_id,
            message: e.to_string(),
        };
    }
    if let Err(e) = config::save_pending(&store) {
        return ServiceResult::Error {
            req_id,
            message: format!("save pending: {e}"),
        };
    }
    ServiceResult::PendingChanged { req_id, store }
}

async fn search_projects(req_id: u64, board_id: String, query: String) -> ServiceResult {
    let cfg = match config::load_config() {
        Ok(c) => c,
        Err(e) => {
            return ServiceResult::Error {
                req_id,
                message: format!("load config: {e}"),
            }
        }
    };
    let Some(board_cfg) = cfg.boards.iter().find(|b| b.id == board_id) else {
        return ServiceResult::Error {
            req_id,
            message: format!("board '{board_id}' not found"),
        };
    };
    let board = match crate::boards::build_board(board_cfg) {
        Ok(b) => b,
        Err(e) => {
            return ServiceResult::Error {
                req_id,
                message: format!("board init: {e}"),
            }
        }
    };
    match board.search_projects(&query).await {
        Ok(results) => ServiceResult::ProjectsFound { req_id, results },
        Err(e) => ServiceResult::Error {
            req_id,
            message: format!("search projects: {e}"),
        },
    }
}

async fn search_tasks(req_id: u64, project_code: String, query: String) -> ServiceResult {
    let cfg = match config::load_config() {
        Ok(c) => c,
        Err(e) => {
            return ServiceResult::Error {
                req_id,
                message: format!("load config: {e}"),
            }
        }
    };
    let project = match svc::sessions::resolve_project(&cfg, &project_code) {
        Ok(p) => p.clone(),
        Err(e) => {
            return ServiceResult::Error {
                req_id,
                message: e.to_string(),
            }
        }
    };
    match svc::sessions::perform_search_tasks(&cfg, &project, &query).await {
        Ok(results) => ServiceResult::TasksFound { req_id, results },
        Err(e) => ServiceResult::Error {
            req_id,
            message: e.to_string(),
        },
    }
}

fn add_project_board(
    req_id: u64,
    code: String,
    board_id: String,
    remote: crate::boards::RemoteProject,
) -> ServiceResult {
    let mut cfg = match config::load_config() {
        Ok(c) => c,
        Err(e) => {
            return ServiceResult::Error {
                req_id,
                message: format!("load config: {e}"),
            }
        }
    };
    if let Err(e) =
        svc::projects::link_board_to_project(&mut cfg, &code, &board_id, remote.id, remote.name)
    {
        return ServiceResult::Error {
            req_id,
            message: e.to_string(),
        };
    }
    ServiceResult::ConfigChanged {
        req_id,
        config: cfg,
    }
}

fn add_project_clock(
    req_id: u64,
    code: String,
    clock_choice: crate::tui::messages::ClockChoice,
) -> ServiceResult {
    let mut cfg = match config::load_config() {
        Ok(c) => c,
        Err(e) => {
            return ServiceResult::Error {
                req_id,
                message: format!("load config: {e}"),
            }
        }
    };
    let clock_id = match clock_choice {
        crate::tui::messages::ClockChoice::Existing(id) => id,
        crate::tui::messages::ClockChoice::DeriveFromBoard(board_id) => {
            match svc::projects::derive_jira_clock_from_board(&mut cfg, &board_id) {
                Ok(id) => id,
                Err(e) => {
                    return ServiceResult::Error {
                        req_id,
                        message: e.to_string(),
                    }
                }
            }
        }
    };
    if let Err(e) = svc::projects::link_clock_to_project(&mut cfg, &code, &clock_id) {
        return ServiceResult::Error {
            req_id,
            message: e.to_string(),
        };
    }
    ServiceResult::ConfigChanged {
        req_id,
        config: cfg,
    }
}

fn remove_project_integration(
    req_id: u64,
    code: String,
    kind: crate::services::projects::IntegrationKind,
    target_id: String,
) -> ServiceResult {
    let mut cfg = match config::load_config() {
        Ok(c) => c,
        Err(e) => {
            return ServiceResult::Error {
                req_id,
                message: format!("load config: {e}"),
            }
        }
    };
    if let Err(e) = svc::projects::unlink_integration(&mut cfg, &code, kind, &target_id) {
        return ServiceResult::Error {
            req_id,
            message: e.to_string(),
        };
    }
    ServiceResult::ConfigChanged {
        req_id,
        config: cfg,
    }
}

fn auth_login_board(
    req_id: u64,
    draft: crate::services::auth::BoardDraft,
    secret: String,
) -> ServiceResult {
    let mut cfg = match config::load_config() {
        Ok(c) => c,
        Err(e) => {
            return ServiceResult::Error {
                req_id,
                message: format!("load config: {e}"),
            }
        }
    };
    if let Err(e) = svc::auth::login_board(&mut cfg, draft, &secret) {
        return ServiceResult::Error {
            req_id,
            message: e.to_string(),
        };
    }
    ServiceResult::ConfigChanged {
        req_id,
        config: cfg,
    }
}

fn auth_login_clock(
    req_id: u64,
    draft: crate::services::auth::ClockDraft,
    secret: String,
) -> ServiceResult {
    let mut cfg = match config::load_config() {
        Ok(c) => c,
        Err(e) => {
            return ServiceResult::Error {
                req_id,
                message: format!("load config: {e}"),
            }
        }
    };
    if let Err(e) = svc::auth::login_clock(&mut cfg, draft, &secret) {
        return ServiceResult::Error {
            req_id,
            message: e.to_string(),
        };
    }
    ServiceResult::ConfigChanged {
        req_id,
        config: cfg,
    }
}

fn auth_logout_board(req_id: u64, id: String) -> ServiceResult {
    let mut cfg = match config::load_config() {
        Ok(c) => c,
        Err(e) => {
            return ServiceResult::Error {
                req_id,
                message: format!("load config: {e}"),
            }
        }
    };
    if let Err(e) = svc::auth::logout_board(&mut cfg, &id) {
        return ServiceResult::Error {
            req_id,
            message: e.to_string(),
        };
    }
    ServiceResult::ConfigChanged {
        req_id,
        config: cfg,
    }
}

fn auth_logout_clock(req_id: u64, id: String) -> ServiceResult {
    let mut cfg = match config::load_config() {
        Ok(c) => c,
        Err(e) => {
            return ServiceResult::Error {
                req_id,
                message: format!("load config: {e}"),
            }
        }
    };
    if let Err(e) = svc::auth::logout_clock(&mut cfg, &id) {
        return ServiceResult::Error {
            req_id,
            message: e.to_string(),
        };
    }
    ServiceResult::ConfigChanged {
        req_id,
        config: cfg,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::models::PendingEntry;

    fn entry(idx: u32) -> PendingEntry {
        PendingEntry {
            idx,
            clock_ids: vec!["jira".into()],
            pushed_clock_ids: Vec::new(),
            clock_id: None,
            project_code: "JP".into(),
            platform_project_name: "Project".into(),
            task_id: format!("1000{idx}"),
            task_key: Some(format!("JP-{idx}")),
            task_title: "Task".into(),
            description: "Task".into(),
            date: NaiveDate::from_ymd_opt(2026, 12, 8).unwrap(),
            start_time: None,
            end_time: None,
            hours: 1.0,
        }
    }

    #[test]
    fn last_task_is_the_newest_queued_or_pushed() {
        let mut pending = PendingStore::default();
        let mut history = HistoryStore::default();
        assert!(last_task(&pending, &history).is_none());

        pending.entries = vec![entry(2), entry(1)];
        assert_eq!(last_task(&pending, &history).unwrap().1.key, "JP-2");

        history.record(&entry(5), "jira", "r1".into());
        assert_eq!(last_task(&pending, &history).unwrap().1.key, "JP-5");
    }
}
