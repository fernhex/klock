//! A one-line picture of a day: each entry is a block on an hour scale, so gaps and
//! overlaps are visible at a glance. The layout maths is pure and tested; `draw`
//! only paints it.

use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use crate::tui::theme;
use crate::utils::time::MINUTES_PER_DAY;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Queued,
    Partial,
    Pushed,
    Running,
}

/// One entry on the day, in minutes since that day's midnight. `end` past 1440 is the
/// next day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    pub start: u32,
    pub end: u32,
    pub kind: Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cell {
    Empty,
    Busy(Kind),
    Overlap,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Layout {
    pub from: u32,
    pub to: u32,
    pub cells: Vec<Cell>,
    /// (column, "09") for each hour label that fits.
    pub labels: Vec<(usize, String)>,
    pub now_col: Option<usize>,
}

const DEFAULT_FROM: u32 = 8 * 60;
const DEFAULT_TO: u32 = 18 * 60;

pub fn layout(spans: &[Slot], width: usize, now: Option<u32>) -> Layout {
    let width = width.max(1);
    let earliest = spans.iter().map(|s| s.start).chain(now).min();
    // `now + 1` so a marker exactly on the hour still falls inside the range.
    let latest = spans.iter().map(|s| s.end).chain(now.map(|n| n + 1)).max();
    let from = earliest.map_or(DEFAULT_FROM, |e| DEFAULT_FROM.min(e / 60 * 60));
    let to = latest
        .map_or(DEFAULT_TO, |l| DEFAULT_TO.max(l.div_ceil(60) * 60))
        .min(from + 2 * MINUTES_PER_DAY)
        .max(from + 60);
    let range = (to - from) as f64;
    let col_of = |m: u32| -> usize {
        (((m.saturating_sub(from)) as f64 / range) * width as f64).floor() as usize
    };

    let mut cells = vec![Cell::Empty; width];
    let mut painted = vec![false; spans.len()];
    for (i, cell) in cells.iter_mut().enumerate() {
        let mid = from as f64 + (i as f64 + 0.5) * range / width as f64;
        let covering: Vec<(usize, &Slot)> = spans
            .iter()
            .enumerate()
            .filter(|(_, s)| (s.start as f64) <= mid && mid < s.end as f64)
            .collect();
        *cell = match covering.as_slice() {
            [] => Cell::Empty,
            [(j, s)] => {
                painted[*j] = true;
                Cell::Busy(s.kind)
            }
            many => {
                for (j, _) in many {
                    painted[*j] = true;
                }
                Cell::Overlap
            }
        };
    }
    // An entry shorter than one column still gets one cell.
    for (s, done) in spans.iter().zip(&painted) {
        if !done {
            let c = col_of(s.start).min(width - 1);
            cells[c] = match cells[c] {
                Cell::Empty => Cell::Busy(s.kind),
                _ => Cell::Overlap,
            };
        }
    }

    let cols_per_hour = width as f64 * 60.0 / range;
    let step = [1u32, 2, 3, 4, 6, 12]
        .into_iter()
        .find(|s| cols_per_hour * *s as f64 >= 3.0)
        .unwrap_or(24);
    let mut labels = Vec::new();
    let mut next_free = 0usize;
    let mut hour = from.div_ceil(60);
    while hour * 60 < to {
        if hour % step == 0 {
            let col = col_of(hour * 60);
            if col >= next_free && col + 2 <= width {
                labels.push((col, format!("{:02}", hour % 24)));
                next_free = col + 3;
            }
        }
        hour += 1;
    }

    let now_col = now
        .filter(|n| *n >= from && *n < to)
        .map(|n| col_of(n).min(width - 1));
    Layout {
        from,
        to,
        cells,
        labels,
        now_col,
    }
}

/// Paints the timeline in three rows: hour labels, the bar, and markers
/// (`^` under overlaps, `▲` at the current time).
pub fn draw(frame: &mut Frame, area: Rect, spans: &[Slot], now: Option<u32>) {
    if area.height < 2 || area.width < 10 {
        return;
    }
    let width = area.width as usize;
    let l = layout(spans, width, now);

    let mut label_row = vec![' '; width];
    for (col, text) in &l.labels {
        for (k, ch) in text.chars().enumerate() {
            if col + k < width {
                label_row[col + k] = ch;
            }
        }
    }
    let labels: String = label_row.into_iter().collect();

    let bar: Vec<Span> = l
        .cells
        .iter()
        .map(|c| match c {
            Cell::Empty => Span::styled("─", theme::muted()),
            Cell::Busy(k) => Span::styled(kind_glyph(*k), kind_style(*k)),
            Cell::Overlap => Span::styled("█", theme::error()),
        })
        .collect();

    let markers: Vec<Span> = (0..width)
        .map(|i| {
            if l.cells[i] == Cell::Overlap {
                Span::styled("^", theme::error())
            } else if l.now_col == Some(i) {
                Span::styled("▲", theme::live())
            } else {
                Span::raw(" ")
            }
        })
        .collect();

    let mut rows = vec![Line::styled(labels, theme::muted()), Line::from(bar)];
    if area.height >= 3 {
        rows.push(Line::from(markers));
    }
    frame.render_widget(Paragraph::new(rows), area);
}

pub fn kind_glyph(k: Kind) -> &'static str {
    match k {
        Kind::Running => "▓",
        _ => "█",
    }
}

pub fn kind_style(k: Kind) -> Style {
    match k {
        Kind::Queued => theme::accent(),
        Kind::Partial => theme::warn(),
        Kind::Pushed => theme::ok(),
        Kind::Running => theme::live(),
    }
}

/// Legend for the bar, so colour is never the only signal.
pub fn legend() -> Line<'static> {
    let item = |k: Kind, label: &'static str| {
        vec![
            Span::styled(kind_glyph(k), kind_style(k)),
            Span::styled(format!(" {label}   "), theme::muted()),
        ]
    };
    let mut spans = Vec::new();
    spans.extend(item(Kind::Queued, "queued"));
    spans.extend(item(Kind::Pushed, "pushed"));
    spans.extend(item(Kind::Running, "running"));
    spans.push(Span::styled("█^", theme::error()));
    spans.push(Span::styled(" overlap", theme::muted()));
    Line::from(spans)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(start: u32, end: u32) -> Slot {
        Slot {
            start,
            end,
            kind: Kind::Queued,
        }
    }

    #[test]
    fn empty_day_shows_working_hours() {
        let l = layout(&[], 40, None);
        assert_eq!((l.from, l.to), (8 * 60, 18 * 60));
        assert!(l.cells.iter().all(|c| *c == Cell::Empty));
        assert_eq!(l.labels.first(), Some(&(0, "08".to_string())));
    }

    #[test]
    fn range_grows_to_fit_early_and_late_entries() {
        let l = layout(
            &[s(6 * 60 + 30, 7 * 60), s(20 * 60, 21 * 60 + 15)],
            60,
            None,
        );
        assert_eq!((l.from, l.to), (6 * 60, 22 * 60));
    }

    #[test]
    fn overnight_entry_extends_past_midnight() {
        let l = layout(&[s(23 * 60, 25 * 60)], 60, None);
        assert_eq!(l.to, 25 * 60);
        assert!(l.labels.iter().any(|(_, t)| t == "00"));
    }

    #[test]
    fn entries_fill_their_columns() {
        // 10 hours over 10 columns: one column per hour.
        let l = layout(&[s(9 * 60, 11 * 60)], 10, None);
        assert_eq!(l.cells[0], Cell::Empty);
        assert_eq!(l.cells[1], Cell::Busy(Kind::Queued));
        assert_eq!(l.cells[2], Cell::Busy(Kind::Queued));
        assert_eq!(l.cells[3], Cell::Empty);
    }

    #[test]
    fn overlaps_are_marked() {
        let l = layout(&[s(9 * 60, 11 * 60), s(10 * 60, 12 * 60)], 10, None);
        assert_eq!(l.cells[1], Cell::Busy(Kind::Queued));
        assert_eq!(l.cells[2], Cell::Overlap);
        assert_eq!(l.cells[3], Cell::Busy(Kind::Queued));
    }

    #[test]
    fn back_to_back_entries_do_not_overlap() {
        let l = layout(&[s(9 * 60, 10 * 60), s(10 * 60, 11 * 60)], 10, None);
        assert!(!l.cells.contains(&Cell::Overlap));
    }

    #[test]
    fn short_entry_still_gets_a_cell() {
        let l = layout(&[s(9 * 60, 9 * 60 + 5)], 10, None);
        assert_eq!(l.cells[1], Cell::Busy(Kind::Queued));
    }

    #[test]
    fn now_marker_lands_in_range() {
        let l = layout(&[], 10, Some(13 * 60));
        assert_eq!(l.now_col, Some(5));
        let late = layout(&[], 10, Some(23 * 60));
        assert_eq!(late.to, 23 * 60 + 60);
        assert!(late.now_col.is_some());
    }

    #[test]
    fn labels_never_collide() {
        for width in [12, 20, 33, 47, 80, 140] {
            let l = layout(&[s(0, 24 * 60)], width, None);
            for pair in l.labels.windows(2) {
                assert!(pair[1].0 >= pair[0].0 + 3, "width {width}: {:?}", l.labels);
            }
        }
    }
}
