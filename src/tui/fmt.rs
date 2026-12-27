//! Text helpers for the TUI: durations, dates, widths.

use chrono::{DateTime, Duration, Local, NaiveDate, Timelike};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::config::models::Session;

/// "1:05:09" for a running timer.
pub fn hms(d: Duration) -> String {
    let s = d.num_seconds().max(0);
    format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
}

/// "1h 05m", or "45m" under an hour. Shorter than `format_minutes` for tight columns.
pub fn short_minutes(minutes: u32) -> String {
    if minutes < 60 {
        format!("{minutes}m")
    } else {
        format!("{}h {:02}m", minutes / 60, minutes % 60)
    }
}

/// "Wed 17 Dec".
pub fn day_label(date: NaiveDate) -> String {
    date.format("%a %d %b").to_string()
}

/// "Wed 17 Dec 2026".
pub fn day_label_long(date: NaiveDate) -> String {
    date.format("%a %d %b %Y").to_string()
}

/// "today", "yesterday", "tomorrow", or "" for other dates.
pub fn relative_day(date: NaiveDate, today: NaiveDate) -> &'static str {
    match (date - today).num_days() {
        0 => "today",
        -1 => "yesterday",
        1 => "tomorrow",
        _ => "",
    }
}

/// "HHMM" → "HH:MM" for display. Anything else is returned as is.
pub fn colon_time(hhmm: &str) -> String {
    if hhmm.len() == 4 && hhmm.chars().all(|c| c.is_ascii_digit()) {
        format!("{}:{}", &hhmm[..2], &hhmm[2..])
    } else {
        hhmm.to_string()
    }
}

/// When the running session started, as a local time. A start time typed by the user
/// (HHMM) wins over the moment the session was created. A typed time later than the
/// creation moment means the previous day (started at 00:10 with "2350").
pub fn session_start(session: &Session) -> DateTime<Local> {
    let created = session.started_at;
    let Some(minutes) = session
        .start_time_override
        .as_deref()
        .and_then(crate::utils::time::hhmm_to_minutes)
    else {
        return created;
    };
    let typed = created
        .with_hour(minutes / 60)
        .and_then(|t| t.with_minute(minutes % 60))
        .and_then(|t| t.with_second(0))
        .and_then(|t| t.with_nanosecond(0))
        .unwrap_or(created);
    if typed > created + Duration::minutes(1) {
        typed - Duration::days(1)
    } else {
        typed
    }
}

/// Minutes since midnight of `t`.
pub fn minutes_of_day(t: DateTime<Local>) -> u32 {
    t.hour() * 60 + t.minute()
}

/// Parses a duration typed in the edit form: "1.5", "1h30m", "1h 30m", "1h", "90m",
/// "1:30". Returns whole minutes.
pub fn parse_duration(input: &str) -> Option<u32> {
    let s: String = input
        .trim()
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if s.is_empty() {
        return None;
    }
    if let Some((h, m)) = s.split_once(':') {
        let h: u32 = h.parse().ok()?;
        let m: u32 = m.parse().ok()?;
        return (m < 60).then_some(h * 60 + m);
    }
    if s.contains('h') || s.contains('m') {
        let (h, rest) = match s.split_once('h') {
            Some((h, rest)) => (h.parse::<u32>().ok()?, rest),
            None => (0, s.as_str()),
        };
        let m = match rest.strip_suffix('m') {
            Some(m) if !m.is_empty() => m.parse::<u32>().ok()?,
            Some(_) => return None,
            None if rest.is_empty() => 0,
            None => return None,
        };
        return Some(h * 60 + m);
    }
    let hours: f64 = s.parse().ok()?;
    if !hours.is_finite() || hours < 0.0 {
        return None;
    }
    Some((hours * 60.0).round() as u32)
}

/// Cuts `s` to at most `width` terminal columns, ending with "…" when cut.
pub fn truncate(s: &str, width: usize) -> String {
    if s.width() <= width {
        return s.to_string();
    }
    if width == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in s.chars() {
        let w = c.width().unwrap_or(0);
        if used + w + 1 > width {
            break;
        }
        out.push(c);
        used += w;
    }
    out.push('…');
    out
}

/// Pads or cuts `s` to exactly `width` columns.
pub fn fit(s: &str, width: usize) -> String {
    let t = truncate(s, width);
    let pad = width.saturating_sub(t.width());
    format!("{t}{}", " ".repeat(pad))
}

/// "1 entry", "3 entries".
pub fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn hms_formats_hours_minutes_seconds() {
        assert_eq!(hms(Duration::seconds(0)), "0:00:00");
        assert_eq!(hms(Duration::seconds(3909)), "1:05:09");
        assert_eq!(hms(Duration::seconds(-5)), "0:00:00");
    }

    #[test]
    fn short_minutes_drops_hours_under_one_hour() {
        assert_eq!(short_minutes(45), "45m");
        assert_eq!(short_minutes(65), "1h 05m");
    }

    #[test]
    fn durations_parse_in_every_supported_form() {
        assert_eq!(parse_duration("1.5"), Some(90));
        assert_eq!(parse_duration("1h30m"), Some(90));
        assert_eq!(parse_duration("1h 30m"), Some(90));
        assert_eq!(parse_duration("1h"), Some(60));
        assert_eq!(parse_duration("90m"), Some(90));
        assert_eq!(parse_duration("1:30"), Some(90));
        assert_eq!(parse_duration(" 2H "), Some(120));
    }

    #[test]
    fn bad_durations_are_rejected() {
        assert_eq!(parse_duration(""), None);
        assert_eq!(parse_duration("abc"), None);
        assert_eq!(parse_duration("1:75"), None);
        assert_eq!(parse_duration("1h30"), None);
        assert_eq!(parse_duration("-1"), None);
        assert_eq!(parse_duration("h"), None);
    }

    #[test]
    fn truncate_respects_width() {
        assert_eq!(truncate("hello", 10), "hello");
        assert_eq!(truncate("hello world", 6), "hello…");
        assert_eq!(fit("ab", 4), "ab  ");
        assert_eq!(fit("abcdef", 4), "abc…");
    }

    #[test]
    fn relative_day_names_neighbours() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 17).unwrap();
        assert_eq!(relative_day(today, today), "today");
        assert_eq!(relative_day(today.pred_opt().unwrap(), today), "yesterday");
        assert_eq!(relative_day(today.succ_opt().unwrap(), today), "tomorrow");
        assert_eq!(
            relative_day(NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(), today),
            ""
        );
    }

    fn session(created: DateTime<Local>, start: Option<&str>) -> Session {
        Session {
            project_code: "JP".into(),
            task_id: "1".into(),
            task_key: Some("JP-1".into()),
            task_title: "Task".into(),
            board_id: "b".into(),
            started_at: created,
            start_time_override: start.map(String::from),
            end_time_override: None,
            active_date: created.date_naive(),
        }
    }

    #[test]
    fn session_start_uses_the_typed_time() {
        let created = Local.with_ymd_and_hms(2026, 12, 17, 10, 0, 30).unwrap();
        let start = session_start(&session(created, Some("0915")));
        assert_eq!(
            start,
            Local.with_ymd_and_hms(2026, 12, 17, 9, 15, 0).unwrap()
        );
        assert_eq!(session_start(&session(created, None)), created);
    }

    #[test]
    fn typed_start_after_creation_is_the_previous_day() {
        let created = Local.with_ymd_and_hms(2026, 12, 17, 0, 10, 0).unwrap();
        let start = session_start(&session(created, Some("2350")));
        assert_eq!(
            start,
            Local.with_ymd_and_hms(2026, 12, 16, 23, 50, 0).unwrap()
        );
    }
}
