//! The pending-entry edit form: turns the typed fields into a patch and previews the
//! result with the same rules as `klock pending edit`, so errors show before Enter.

use crate::services::pending::{resolve_edit, PendingPatch, Times};
use crate::tui::fmt::{colon_time, parse_duration, short_minutes};
use crate::tui::modal::PendingEditDraft;

/// The patch the form would send, and the times it would produce.
pub fn preview(
    current: &Times,
    fields: &PendingEditDraft,
) -> Result<(PendingPatch, Times), String> {
    let start = fields.start.value().trim().to_string();
    let end = fields.end.value().trim().to_string();
    let hours_raw = fields.hours.value().trim().to_string();

    let hours = if hours_raw == fields.initial_hours {
        None
    } else {
        let minutes = parse_duration(&hours_raw)
            .ok_or_else(|| "Duration: use 1h 30m, 90m, 1.5 or 1:30.".to_string())?;
        Some(minutes as f32 / 60.0)
    };
    let start = (start != fields.initial_start).then_some(start);
    let end = (end != fields.initial_end).then_some(end);

    let times = resolve_edit(current, start.as_deref(), end.as_deref(), hours)
        .map_err(|e| e.to_string())?;
    let patch = PendingPatch {
        hours,
        start,
        end,
        description: Some(fields.description.value().to_string()),
        task: None,
    };
    Ok((patch, times))
}

/// "09:00-10:30, 1h 30m", for the preview line.
pub fn describe(times: &Times) -> String {
    let duration = hours_field(times.hours);
    match (&times.start, &times.end) {
        (Some(s), Some(e)) => {
            let next_day = if e < s { ", ends the next day" } else { "" };
            format!("{}-{}, {duration}{next_day}", colon_time(s), colon_time(e))
        }
        _ => format!("{duration}, without a start and end time"),
    }
}

/// The duration as the form shows it ("1h 30m"), from an entry's hours.
pub fn hours_field(hours: f32) -> String {
    short_minutes(crate::services::audit::entry_minutes_of(hours))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tui_input::Input;

    fn draft(start: &str, end: &str, hours: &str) -> PendingEditDraft {
        PendingEditDraft {
            start: Input::new(start.into()),
            end: Input::new(end.into()),
            hours: Input::new(hours.into()),
            description: Input::new("desc".into()),
            initial_start: "0900".into(),
            initial_end: "1000".into(),
            initial_hours: "1h 00m".into(),
        }
    }

    fn current() -> Times {
        Times {
            start: Some("0900".into()),
            end: Some("1000".into()),
            hours: 1.0,
        }
    }

    #[test]
    fn untouched_form_changes_only_the_description() {
        let (patch, times) = preview(&current(), &draft("0900", "1000", "1h 00m")).unwrap();
        assert!(patch.start.is_none() && patch.end.is_none() && patch.hours.is_none());
        assert_eq!(times.end.as_deref(), Some("1000"));
    }

    #[test]
    fn new_end_recalculates_the_duration() {
        let (_, times) = preview(&current(), &draft("0900", "1030", "1h 00m")).unwrap();
        assert!((times.hours - 1.5).abs() < 1e-3);
    }

    #[test]
    fn new_duration_moves_the_end() {
        let (_, times) = preview(&current(), &draft("0900", "1000", "2h")).unwrap();
        assert_eq!(times.end.as_deref(), Some("1100"));
    }

    #[test]
    fn bad_input_explains_itself() {
        let err = preview(&current(), &draft("0900", "1000", "abc")).unwrap_err();
        assert!(err.starts_with("Duration"));
        assert!(preview(&current(), &draft("25", "1000", "1h 00m")).is_err());
    }

    #[test]
    fn hours_field_round_trips_through_the_parser() {
        for h in [0.25f32, 1.0, 1.5, 7.75] {
            let text = hours_field(h);
            assert_eq!(
                parse_duration(&text),
                Some((h * 60.0).round() as u32),
                "{text}"
            );
        }
    }
}
