//! Dates for memories and questions, the way Hindsight keeps them: a memory carries when it *happened*
//! (`occurred_start_ms`..`occurred_end_ms`) apart from when it was kept (`created_ms`, Hindsight's
//! `mentioned_at`). Hindsight has a model read the dates out of the text. Ergon reads the common phrasings by
//! rule ("yesterday", "last week", "3 days ago", "March 3", "in 2025", "2026-03-04") and lets the agent pass
//! `occurred` when it knows better. The same reader understands a question's time ("what happened last week").

use crate::hindsight_memory::HindsightItem;
use crate::scheduler::{civil_from_days, days_from_civil};

pub(crate) const DAY_MS: u64 = 86_400_000;
const RECENCY_WINDOW_DAYS: f64 = 365.0;

fn day_start(days: i64) -> u64 {
    days.max(0) as u64 * DAY_MS
}

fn day_span(year: i64, month: u32, day: u32) -> (u64, u64) {
    let start = day_start(days_from_civil(year, month, day));
    (start, start + DAY_MS)
}

fn month_span(year: i64, month: u32) -> (u64, u64) {
    let (ny, nm) = if month == 12 { (year + 1, 1) } else { (year, month + 1) };
    (day_start(days_from_civil(year, month, 1)), day_start(days_from_civil(ny, nm, 1)))
}

fn year_span(year: i64) -> (u64, u64) {
    (day_start(days_from_civil(year, 1, 1)), day_start(days_from_civil(year + 1, 1, 1)))
}

/// The month `back` months before (negative: after) the one containing `today`.
fn month_back(today: i64, back: i64) -> (u64, u64) {
    let (y, m, _) = civil_from_days(today);
    let at = i64::from(m) - 1 - back;
    month_span(y + at.div_euclid(12), at.rem_euclid(12) as u32 + 1)
}

const MONTHS: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
const WEEKDAYS: [&str; 7] = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];

fn month_number(word: &str) -> Option<u32> {
    let abbr = matches!(word, "jan" | "feb" | "apr" | "jun" | "jul" | "aug" | "sep" | "sept" | "oct" | "nov" | "dec");
    MONTHS.iter().position(|m| *m == word || (abbr && m.starts_with(&word[..3]))).map(|p| p as u32 + 1)
}

fn count_word(word: &str) -> Option<i64> {
    match word {
        "a" | "an" | "one" => Some(1),
        "two" => Some(2),
        "three" => Some(3),
        "four" => Some(4),
        "five" => Some(5),
        "six" => Some(6),
        _ => word.parse().ok().filter(|n| *n > 0 && *n < 1000),
    }
}

fn year_of(token: &str) -> Option<i64> {
    token.parse::<i64>().ok().filter(|y| token.len() == 4 && (1900..2100).contains(y))
}

/// `2026-03-04` or `2026-03` anywhere in the text.
fn iso_span(q: &str) -> Option<(u64, u64)> {
    let b = q.as_bytes();
    let digits = |from: usize, to: usize| b.get(from..to).is_some_and(|s| s.iter().all(u8::is_ascii_digit));
    (0..b.len()).find_map(|i| {
        if !(digits(i, i + 4) && b.get(i + 4) == Some(&b'-') && digits(i + 5, i + 7)) {
            return None;
        }
        let (y, m) = (q[i..i + 4].parse::<i64>().ok()?, q[i + 5..i + 7].parse::<u32>().ok()?);
        if !(1900..2100).contains(&y) || !(1..=12).contains(&m) {
            return None;
        }
        if b.get(i + 7) == Some(&b'-') && digits(i + 8, i + 10) {
            let d = q[i + 8..i + 10].parse::<u32>().ok().filter(|d| (1..=31).contains(d))?;
            return Some(day_span(y, m, d));
        }
        Some(month_span(y, m))
    })
}

/// The span of time `text` is about, UTC, read against `now_ms`: "today", "yesterday", "tomorrow", "this/last/next
/// week|month|year", "last friday", "3 days ago", "in March", "March 3", "3 March 2026", "in 2025", "2026-03-04".
pub(crate) fn date_span(text: &str, now_ms: u64) -> Option<(u64, u64)> {
    let q = text.to_lowercase();
    if let Some(span) = iso_span(&q) {
        return Some(span);
    }
    let w: Vec<&str> = q.split(|c: char| !c.is_alphanumeric()).filter(|s| !s.is_empty()).collect();
    let today = (now_ms / DAY_MS) as i64;
    let (cy, cm, cd) = civil_from_days(today);
    let this_week = today - (today + 3).rem_euclid(7);
    for (i, word) in w.iter().enumerate() {
        let next = w.get(i + 1).copied().unwrap_or("");
        let prev = if i > 0 { w[i - 1] } else { "" };
        let shift = match *word {
            "last" => -1,
            "next" => 1,
            _ => 0,
        };
        match (*word, next) {
            ("today", _) => return Some((day_start(today), day_start(today + 1))),
            ("yesterday", _) => return Some((day_start(today - 1), day_start(today))),
            ("tomorrow", _) => return Some((day_start(today + 1), day_start(today + 2))),
            ("this" | "last" | "next", "week") => return Some((day_start(this_week + 7 * shift), day_start(this_week + 7 * shift + 7))),
            ("this" | "last" | "next", "month") => return Some(month_back(today, -shift)),
            ("this" | "last" | "next", "year") => return Some(year_span(cy + shift)),
            ("last", day) if WEEKDAYS.contains(&day) => {
                let target = WEEKDAYS.iter().position(|d| *d == day).unwrap_or(0) as i64;
                let ago = (today + 3).rem_euclid(7) - target;
                let ago = if ago <= 0 { ago + 7 } else { ago };
                return Some((day_start(today - ago), day_start(today - ago + 1)));
            }
            _ => {}
        }
        if let (Some(n), true) = (count_word(word), w.get(i + 2) == Some(&"ago")) {
            return match next.trim_end_matches('s') {
                "day" => Some((day_start(today - n), day_start(today - n + 1))),
                "week" => Some((day_start(today - 7 * n - 3), day_start(today - 7 * n + 4))),
                "month" => Some(month_back(today, n)),
                "year" => Some(year_span(cy - n)),
                _ => None,
            };
        }
        if let Some(m) = month_number(word) {
            let day_of = |t: &str| t.parse::<u32>().ok().filter(|d| t.len() <= 2 && (1..=31).contains(d));
            let (day, year_at) = match (day_of(next), day_of(prev)) {
                (Some(d), _) => (Some(d), i + 2),
                (None, Some(d)) => (Some(d), i + 1),
                _ => (None, i + 1),
            };
            let year = w.get(year_at).and_then(|t| year_of(t));
            // "may" is also a verb: it is a month after in/during/of, or beside a day or year.
            if *word != "may" || matches!(prev, "in" | "during" | "of") || day.is_some() || year.is_some() {
                let later = day.map_or(m > cm, |d| (m, d) > (cm, cd));
                let year = year.unwrap_or(if later { cy - 1 } else { cy });
                return Some(day.map_or_else(|| month_span(year, m), |d| day_span(year, m, d)));
            }
        }
        if let (true, Some(y)) = (matches!(prev, "in" | "during" | "of" | "from"), year_of(word)) {
            return Some(year_span(y));
        }
    }
    None
}

/// What the agent passed as `occurred` ("2026-03-04", "March 2026", "2026-03-01..2026-03-05"), else what the text says.
pub(crate) fn occurred_span(explicit: Option<&str>, content: &str, now_ms: u64) -> Option<(u64, u64)> {
    match explicit.map(str::trim).filter(|s| !s.is_empty()) {
        Some(text) => match text.split_once("..") {
            Some((from, to)) => Some((date_span(from, now_ms)?.0, date_span(to, now_ms)?.1)),
            None => date_span(text, now_ms),
        },
        None => date_span(content, now_ms),
    }
}

/// The one time a memory is placed at (Hindsight's `_best_date`): the middle of when it happened, else the start
/// or end it has, else when it was kept.
pub(crate) fn event_date(it: &HindsightItem) -> u64 {
    match (it.occurred_start_ms, it.occurred_end_ms) {
        (Some(s), Some(e)) => s + e.saturating_sub(s) / 2,
        (Some(t), None) | (None, Some(t)) => t,
        (None, None) => it.created_ms,
    }
}

/// Whether the memory belongs to the window: what happened overlaps it, or it was kept inside it.
pub(crate) fn in_window(it: &HindsightItem, start: u64, end: u64) -> bool {
    let overlaps = match (it.occurred_start_ms, it.occurred_end_ms) {
        (Some(s), Some(e)) => s <= end && e >= start,
        (Some(t), None) | (None, Some(t)) => t >= start && t < end,
        (None, None) => false,
    };
    overlaps || (it.created_ms >= start && it.created_ms < end)
}

/// A date given only to the month or year is a whole calendar period, not an instant.
fn spans_calendar_period(start: u64, end: u64) -> bool {
    let span = end.saturating_sub(start);
    let (y, m, _) = civil_from_days((start / DAY_MS) as i64);
    let month = month_span(y, m);
    let year = year_span(y);
    [month.1 - month.0, year.1 - year.0].iter().any(|period| span <= *period && span + DAY_MS >= *period)
}

/// Hindsight's freshness signal in [0, 1] (0.5 neutral): linear over a year with a floor of 0.1. A memory dated
/// only to a month or year is scored from the end of that period and never above neutral (the end is a bound, not
/// an observation); otherwise from when it happened, else from when it was kept or last confirmed.
pub(crate) fn recency(it: &HindsightItem, now: u64) -> f64 {
    let decay = |at: u64| (1.0 - now.saturating_sub(at) as f64 / DAY_MS as f64 / RECENCY_WINDOW_DAYS).clamp(0.1, 1.0);
    match (it.occurred_start_ms, it.occurred_end_ms) {
        (Some(s), Some(e)) if spans_calendar_period(s, e) => decay(e).min(0.5),
        (Some(s), _) => decay(s),
        _ => decay(it.updated_ms.max(it.created_ms)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(y: i64, m: u32, d: u32) -> u64 {
        day_start(days_from_civil(y, m, d))
    }

    // 2026-12-07 12:00 UTC, a Monday.
    fn now() -> u64 {
        day(2026, 12, 7) + 12 * 3_600_000
    }

    #[test]
    fn text_names_the_span_it_is_about() {
        assert_eq!(date_span("what did we do yesterday?", now()), Some((day(2026, 12, 6), day(2026, 12, 7))));
        assert_eq!(date_span("notes from last week", now()), Some((day(2026, 11, 30), day(2026, 12, 7))));
        assert_eq!(date_span("next week", now()), Some((day(2026, 12, 14), day(2026, 12, 21))));
        assert_eq!(date_span("3 days ago", now()), Some((day(2026, 12, 4), day(2026, 12, 5))));
        assert_eq!(date_span("what happened last month", now()), Some((day(2026, 11, 1), day(2026, 12, 1))));
        assert_eq!(date_span("next month", now()), Some((day(2027, 1, 1), day(2027, 2, 1))));
        assert_eq!(date_span("orders in March", now()), Some((day(2026, 3, 1), day(2026, 4, 1))));
        assert_eq!(date_span("the January 2025 audit", now()), Some((day(2025, 1, 1), day(2025, 2, 1))));
        assert_eq!(date_span("what happened in 2025", now()), Some((day(2025, 1, 1), day(2026, 1, 1))));
        assert_eq!(date_span("two months ago", now()), Some((day(2026, 10, 1), day(2026, 11, 1))));
        assert_eq!(date_span("tomorrow", now()), Some((day(2026, 12, 8), day(2026, 12, 9))));
        // Days: "March 3", "3 March 2025", an ISO date, and last Friday (Dec 4; Monday is today).
        assert_eq!(date_span("the board moved on March 3", now()), Some((day(2026, 3, 3), day(2026, 3, 4))));
        assert_eq!(date_span("signed 3 March 2025", now()), Some((day(2025, 3, 3), day(2025, 3, 4))));
        assert_eq!(date_span("shipped 2026-03-04 to Acme", now()), Some((day(2026, 3, 4), day(2026, 3, 5))));
        assert_eq!(date_span("built 2026-03", now()), Some((day(2026, 3, 1), day(2026, 4, 1))));
        assert_eq!(date_span("we met last friday", now()), Some((day(2026, 12, 4), day(2026, 12, 5))));
        // A date later in the year than today is last year's; words that only look like dates are not dates.
        assert_eq!(date_span("december 20", now()), Some((day(2025, 12, 20), day(2025, 12, 21))));
        assert_eq!(date_span("you may need the board", now()), None);
        assert_eq!(date_span("which line is free", now()), None);
        assert_eq!(date_span("line 12 is free", now()), None);
    }

    #[test]
    fn agent_given_dates_win_and_ranges_work() {
        let n = now();
        assert_eq!(occurred_span(Some("2026-03-01..2026-03-05"), "we shipped yesterday", n), Some((day(2026, 3, 1), day(2026, 3, 6))));
        assert_eq!(occurred_span(None, "we shipped yesterday", n), Some((day(2026, 12, 6), day(2026, 12, 7))));
        assert_eq!(occurred_span(Some(" "), "Alice prefers PDF", n), None);
    }

    fn item(start: Option<u64>, end: Option<u64>, kept: u64) -> HindsightItem {
        HindsightItem {
            id: "x".into(),
            kind: "world".into(),
            content: "x".into(),
            entities: vec![],
            confidence: 0.85,
            proof_count: 1,
            source_session_id: "main".into(),
            superseded_by: None,
            occurred_start_ms: start,
            occurred_end_ms: end,
            created_ms: kept,
            updated_ms: kept,
        }
    }

    #[test]
    fn a_memory_sits_where_it_happened_not_where_it_was_kept() {
        let n = now();
        let march = (day(2026, 3, 1), day(2026, 4, 1));
        let it = item(Some(march.0), Some(march.1), n);
        assert_eq!(event_date(&it), march.0 + (march.1 - march.0) / 2);
        assert_eq!(event_date(&item(None, None, n)), n);
        assert!(in_window(&it, day(2026, 3, 10), day(2026, 3, 11)), "what happened across March is in a March day");
        assert!(!in_window(&it, day(2026, 6, 1), day(2026, 7, 1)));
        assert!(in_window(&item(None, None, n), day(2026, 12, 7), day(2026, 12, 8)), "kept today counts as today");
        // Recency: a whole-month date is scored from the month's end and never above neutral; an exact day from that day.
        assert!(recency(&it, n) <= 0.5);
        let old_day = item(Some(day(2025, 1, 5)), Some(day(2025, 1, 6)), n);
        assert!((recency(&old_day, n) - 0.1).abs() < 1e-9, "a year-old day is at the floor");
        let yesterday_kept_long_ago = item(Some(n - DAY_MS), Some(n), day(2020, 1, 1));
        assert!(recency(&yesterday_kept_long_ago, n) > 0.99, "happened yesterday, so fresh whenever it was written down");
    }
}
