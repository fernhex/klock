//! Keys outside dialogs. Each tab's keys live here, and `hints`/`help` are built from
//! the same tables, so the status bar and the help screen can't drift from what the
//! keys do.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::tui::state::Tab;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Quit,
    Help,
    NextTab,
    PrevTab,
    JumpTab(Tab),
    Refresh,
    StartSession,
    ContinueLast,
    StopSession,
    PickDate,
    PrevDay,
    NextDay,
    Today,
    PushDay,
    PushAll,
    PendingEdit,
    PendingRemove,
    ProjectsAdd,
    ProjectsRemove,
    SettingsAdd,
    SettingsRemove,
    SettingsFocusBoards,
    SettingsFocusClocks,
}

pub fn action_for(tab: Tab, key: KeyEvent) -> Option<Action> {
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        return match key.code {
            KeyCode::Char('c') => Some(Action::Quit),
            KeyCode::Char('r') => Some(Action::Refresh),
            _ => None,
        };
    }
    global(key).or_else(|| match tab {
        Tab::Today => today(key),
        Tab::Pending => pending(key),
        Tab::Projects => projects(key),
        Tab::Settings => settings(key),
    })
}

fn global(key: KeyEvent) -> Option<Action> {
    Some(match key.code {
        KeyCode::Char('q') => Action::Quit,
        KeyCode::Char('?') => Action::Help,
        KeyCode::Tab => Action::NextTab,
        KeyCode::BackTab => Action::PrevTab,
        KeyCode::Char('1') => Action::JumpTab(Tab::Today),
        KeyCode::Char('2') => Action::JumpTab(Tab::Pending),
        KeyCode::Char('3') => Action::JumpTab(Tab::Projects),
        KeyCode::Char('4') => Action::JumpTab(Tab::Settings),
        KeyCode::Char('s') => Action::StartSession,
        KeyCode::Char('x') => Action::StopSession,
        _ => return None,
    })
}

fn today(key: KeyEvent) -> Option<Action> {
    Some(match key.code {
        KeyCode::Char('c') => Action::ContinueLast,
        KeyCode::Char('[') | KeyCode::Left => Action::PrevDay,
        KeyCode::Char(']') | KeyCode::Right => Action::NextDay,
        KeyCode::Char('t') => Action::Today,
        KeyCode::Char('D') => Action::PickDate,
        KeyCode::Char('p') => Action::PushDay,
        KeyCode::Char('r') => Action::Refresh,
        _ => return None,
    })
}

fn pending(key: KeyEvent) -> Option<Action> {
    Some(match key.code {
        KeyCode::Char('e') | KeyCode::Enter => Action::PendingEdit,
        KeyCode::Char('d') | KeyCode::Delete => Action::PendingRemove,
        KeyCode::Char('p') => Action::PushDay,
        KeyCode::Char('P') => Action::PushAll,
        KeyCode::Char('r') => Action::Refresh,
        _ => return None,
    })
}

fn projects(key: KeyEvent) -> Option<Action> {
    Some(match key.code {
        KeyCode::Char('a') => Action::ProjectsAdd,
        KeyCode::Char('d') | KeyCode::Delete => Action::ProjectsRemove,
        _ => return None,
    })
}

fn settings(key: KeyEvent) -> Option<Action> {
    Some(match key.code {
        KeyCode::Char('a') => Action::SettingsAdd,
        KeyCode::Char('d') | KeyCode::Delete => Action::SettingsRemove,
        KeyCode::Char('h') | KeyCode::Left => Action::SettingsFocusBoards,
        KeyCode::Char('l') | KeyCode::Right => Action::SettingsFocusClocks,
        _ => return None,
    })
}

/// The few keys shown in the status bar for a tab. `tracking` swaps start for stop.
pub fn hints(tab: Tab, tracking: bool) -> Vec<(&'static str, &'static str)> {
    let session = if tracking {
        ("x", "stop")
    } else {
        ("s", "start")
    };
    let mut h = match tab {
        Tab::Today => vec![session, ("[ ]", "day"), ("p", "push day")],
        Tab::Pending => vec![
            ("↑↓", "select"),
            ("e", "edit"),
            ("d", "remove"),
            ("p", "push day"),
        ],
        Tab::Projects => vec![("↑↓", "select"), ("a", "link"), ("d", "unlink")],
        Tab::Settings => vec![("←→", "pane"), ("a", "log in"), ("d", "log out")],
    };
    if tab == Tab::Today {
        if tracking {
            // Changing the day is refused while a session runs.
            h.retain(|(key, _)| *key != "[ ]");
        } else {
            h.insert(1, ("c", "continue"));
        }
    }
    h.push(("?", "help"));
    h.push(("q", "quit"));
    h
}

/// Every key, grouped, for the help screen.
pub fn help(tab: Tab) -> Vec<(&'static str, Vec<(&'static str, &'static str)>)> {
    let global = vec![
        ("s", "start tracking a ticket"),
        ("x", "stop tracking (queues an entry)"),
        ("Tab  1-4", "switch tab"),
        ("Ctrl-r", "refresh logged time"),
        ("?", "this help"),
        ("q", "quit (a running session keeps running)"),
    ];
    let this_tab = match tab {
        Tab::Today => vec![
            ("c", "continue the last ticket"),
            ("[  ]  ←  →", "previous / next day"),
            ("t", "back to today"),
            ("D", "pick a date"),
            ("p", "push this day's entries"),
            ("r", "refresh logged time"),
        ],
        Tab::Pending => vec![
            ("↑ ↓  j k", "select an entry"),
            ("g  G", "first / last entry"),
            ("e  Enter", "edit times or description"),
            ("d", "remove the entry"),
            ("p", "push the selected entry's day"),
            ("P", "push every day"),
        ],
        Tab::Projects => vec![
            ("↑ ↓  j k", "select a project"),
            ("a", "link a board or clock"),
            ("d", "unlink a board or clock"),
        ],
        Tab::Settings => vec![
            ("← →  h l", "boards / clocks pane"),
            ("↑ ↓  j k", "select"),
            ("a", "log in to a board or clock"),
            ("d", "log out (removes the token)"),
        ],
    };
    vec![(tab.title(), this_tab), ("Everywhere", global)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)
    }

    #[test]
    fn session_keys_work_on_every_tab() {
        for tab in Tab::ALL {
            assert_eq!(action_for(tab, key('s')), Some(Action::StartSession));
            assert_eq!(action_for(tab, key('x')), Some(Action::StopSession));
        }
    }

    #[test]
    fn d_means_remove_only_where_something_is_selected() {
        assert_eq!(
            action_for(Tab::Pending, key('d')),
            Some(Action::PendingRemove)
        );
        assert_eq!(action_for(Tab::Today, key('d')), None);
    }

    #[test]
    fn ctrl_c_quits() {
        let k = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert_eq!(action_for(Tab::Today, k), Some(Action::Quit));
    }

    #[test]
    fn hints_swap_start_for_stop_while_tracking() {
        assert!(hints(Tab::Today, false).contains(&("s", "start")));
        assert!(hints(Tab::Today, true).contains(&("x", "stop")));
        assert!(!hints(Tab::Today, true).contains(&("c", "continue")));
    }
}
