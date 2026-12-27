use chrono::{Duration, Local, NaiveDate};
use crossterm::event::{KeyCode, KeyEvent};
use tui_input::Input;

#[derive(Debug, Clone)]
pub struct DatePickerState {
    pub input: Input,
    pub error: Option<String>,
    seed: NaiveDate,
}

impl DatePickerState {
    pub fn new(seed: NaiveDate) -> Self {
        Self {
            input: Input::new(seed.format("%Y-%m-%d").to_string()),
            error: None,
            seed,
        }
    }

    pub fn resolve(&self) -> Result<NaiveDate, String> {
        NaiveDate::parse_from_str(self.input.value().trim(), "%Y-%m-%d")
            .map_err(|_| "Use YYYY-MM-DD, e.g. 2026-07-01".to_string())
    }

    fn set(&mut self, date: NaiveDate) {
        self.input = Input::new(date.format("%Y-%m-%d").to_string());
        self.error = None;
    }
}

/// ↑/↓ move a day, PgUp/PgDn a week, `t` jumps to today; other keys edit the text.
pub fn handle_key(state: &mut DatePickerState, key: KeyEvent) -> bool {
    let current = state.resolve().unwrap_or(state.seed);
    let moved = match key.code {
        KeyCode::Up => Some(current + Duration::days(1)),
        KeyCode::Down => Some(current - Duration::days(1)),
        KeyCode::PageUp => Some(current + Duration::days(7)),
        KeyCode::PageDown => Some(current - Duration::days(7)),
        KeyCode::Char('t') => Some(Local::now().date_naive()),
        _ => None,
    };
    if let Some(d) = moved {
        state.set(d);
        return true;
    }
    let handled = super::text_input::handle_key(&mut state.input, key);
    if handled {
        state.error = None;
    }
    handled
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyModifiers;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn arrows_step_days_and_weeks() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 17).unwrap();
        let mut s = DatePickerState::new(d);
        handle_key(&mut s, key(KeyCode::Up));
        assert_eq!(
            s.resolve(),
            Ok(NaiveDate::from_ymd_opt(2026, 12, 18).unwrap())
        );
        handle_key(&mut s, key(KeyCode::PageDown));
        assert_eq!(
            s.resolve(),
            Ok(NaiveDate::from_ymd_opt(2026, 12, 11).unwrap())
        );
    }

    #[test]
    fn t_jumps_to_today() {
        let mut s = DatePickerState::new(NaiveDate::from_ymd_opt(2020, 1, 1).unwrap());
        handle_key(&mut s, key(KeyCode::Char('t')));
        assert_eq!(s.resolve(), Ok(Local::now().date_naive()));
    }
}
