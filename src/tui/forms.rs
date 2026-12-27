//! What the start and stop dialogs do with the typed time. The dialog preview and Enter
//! use the same functions, so the preview can't promise something Enter rejects.

use chrono::{DateTime, Local};

use crate::config::models::Session;
use crate::tui::fmt::{minutes_of_day, session_start};
use crate::utils::time::{
    hhmm_from_now, hhmm_to_minutes, minutes_to_hhmm, parse_hhmm, span_minutes,
};

/// HHMM for the typed text; blank means now.
pub fn start_time(input: &str) -> Result<String, String> {
    let input = input.trim();
    if input.is_empty() {
        return Ok(hhmm_from_now());
    }
    parse_hhmm(input).map_err(|_| "Use HHMM, e.g. 0930, or leave it blank for now.".to_string())
}

/// The stop time and the minutes it would queue, or why the session can't stop then.
pub fn stop_time(session: &Session, input: &str) -> Result<(String, u32), String> {
    let stop = start_time(input)?;
    let start = minutes_to_hhmm(minutes_of_day(session_start(session)));
    let minutes = span_minutes(&start, &stop).map_err(|e| e.to_string())?;
    Ok((stop, minutes))
}

/// `hhmm` is still to come today.
pub fn is_later_today(hhmm: &str, now: DateTime<Local>) -> bool {
    hhmm_to_minutes(hhmm).is_some_and(|m| m > minutes_of_day(now))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn session(start: &str) -> Session {
        let created = Local.with_ymd_and_hms(2026, 12, 17, 12, 0, 0).unwrap();
        Session {
            project_code: "JP".into(),
            task_id: "1".into(),
            task_key: None,
            task_title: "Task".into(),
            board_id: "b".into(),
            started_at: created,
            start_time_override: Some(start.into()),
            end_time_override: None,
            active_date: created.date_naive(),
        }
    }

    #[test]
    fn typed_times_are_checked() {
        assert_eq!(start_time(" 0930 ").as_deref(), Ok("0930"));
        assert!(start_time("9999").is_err());
        assert_eq!(start_time("").unwrap().len(), 4);
    }

    #[test]
    fn stop_reports_the_minutes_it_queues() {
        assert_eq!(stop_time(&session("0900"), "1030"), Ok(("1030".into(), 90)));
        assert!(stop_time(&session("0900"), "0900").is_err());
    }

    #[test]
    fn later_today_compares_with_now() {
        let now = Local.with_ymd_and_hms(2026, 12, 17, 12, 0, 0).unwrap();
        assert!(is_later_today("1201", now));
        assert!(!is_later_today("1200", now));
    }
}
