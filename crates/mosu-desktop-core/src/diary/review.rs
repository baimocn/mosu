//! Calendar periods use saved notes only. A review can never become input to another review.
use super::{bounds, drafts::Basis, parse_day};
use crate::Book;
use chrono::{Datelike, Days, Months};
use serde::Serialize;

#[derive(Serialize)]
pub struct Period {
    pub key: String,
    pub start: String,
    pub end: String,
    pub dates: Vec<String>,
    pub shortened: usize,
    #[serde(skip)]
    pub rows: Vec<Basis>,
}
pub fn period(date: &str, unit: &str, book: &Book) -> Result<Period, String> {
    let day = parse_day(date)?;
    let start = match unit {
        "week" => day.checked_sub_days(Days::new(day.weekday().num_days_from_monday() as u64)),
        "month" => day.with_day(1),
        _ => return Err("只支持周记和月度回顾".into()),
    }
    .ok_or("起始日期无效")?;
    let end = if unit == "week" {
        start.checked_add_days(Days::new(7))
    } else {
        start.checked_add_months(Months::new(1))
    }
    .and_then(|v| v.pred_opt())
    .ok_or("结束日期无效")?;
    let mut rows = Vec::new();
    let mut dates = Vec::new();
    let mut shortened = 0;
    for (key, value) in book.notes.range(start.to_string()..=end.to_string()) {
        if value.trim().is_empty() {
            continue;
        }
        let at = bounds(key)?.0;
        let limit = if unit == "week" { 1800 } else { 520 };
        let mut text = value.chars().take(limit).collect::<String>();
        if value.chars().count() > limit {
            shortened += 1;
            text = value.chars().take(limit / 2).collect();
            text.push_str("…（中间略）…");
            let tail = value.chars().rev().take(limit / 2).collect::<Vec<_>>();
            text.extend(tail.into_iter().rev());
        }
        rows.push(Basis {
            at,
            label: "已保存日记".into(),
            who: "我".into(),
            text,
            source: None,
            session: String::new(),
            id: key.clone(),
        });
        dates.push(key.clone());
    }
    Ok(Period {
        key: format!("{unit}-{start}"),
        start: start.to_string(),
        end: end.to_string(),
        dates,
        shortened,
        rows,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn weeks_cross_year_month_includes_leap_day_and_excludes_drafts() {
        let mut book = Book::default();
        for key in [
            "2026-12-27",
            "2026-12-28",
            "2027-01-03",
            "2027-01-04",
            "2024-02-29",
            "2024-03-01",
            "week-2026-12-28",
        ] {
            book.notes.insert(key.into(), key.into());
        }
        book.notes
            .insert("2024-02-01".into(), "头".repeat(900) + "结尾");
        book.notes.insert("2024-02-02".into(), " ".into());
        let w = period("2027-01-01", "week", &book).unwrap();
        assert_eq!(w.dates, ["2026-12-28", "2027-01-03"]);
        let m = period("2024-02-10", "month", &book).unwrap();
        assert_eq!(m.dates, ["2024-02-01", "2024-02-29"]);
        assert_eq!(m.shortened, 1);
        assert!(m.rows[0].text.ends_with("结尾"));
        assert!(period("2026-12-30", "year", &book).is_err());
    }
}
