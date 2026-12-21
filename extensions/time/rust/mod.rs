use crate::launcher::{Hit, SearchBatch};
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};

fn year_month(year: &str, month: &str) -> Option<DateTime<Local>> {
    Utc.with_ymd_and_hms(year.parse().ok()?, month.parse().ok()?, 1, 0, 0, 0)
        .single()
        .map(|d| d.with_timezone(&Local))
}

fn parse(q: &str) -> Option<DateTime<Local>> {
    if q.bytes().all(|b| b.is_ascii_digit()) {
        let ms = match q.len() {
            10 => q.parse::<i64>().ok()? * 1000,
            13 => q.parse::<i64>().ok()?,
            1..=4 => return year_month(q, "1"),
            _ => return None,
        };
        return Local.timestamp_millis_opt(ms).single();
    }
    // 原版仅对 YYYY-MM-DD 使用本地构造器。保留进位与 0–99 年偏移语义。
    if q.len() == 10
        && q.bytes().enumerate().all(|(i, ch)| {
            if i == 4 || i == 7 {
                ch == b'-'
            } else {
                ch.is_ascii_digit()
            }
        })
    {
        let y = q[..4].parse::<i32>().ok()?;
        let m = q[5..7].parse::<i32>().ok()? - 1;
        let day = q[8..].parse::<i64>().ok()?;
        let year = if y < 100 { 1900 + y } else { y } + m.div_euclid(12);
        let date = NaiveDate::from_ymd_opt(year, (m.rem_euclid(12) + 1) as u32, 1)?
            .checked_add_signed(chrono::Duration::days(day - 1))?;
        return Local
            .from_local_datetime(&date.and_hms_opt(0, 0, 0)?)
            .earliest();
    }
    if let Some((year, month)) = q.split_once('-') {
        if year.len() == 4 && month.len() == 2 {
            return year_month(year, month);
        }
    }
    if let Ok(d) = DateTime::parse_from_rfc3339(q).or_else(|_| DateTime::parse_from_rfc2822(q)) {
        return Some(d.with_timezone(&Local));
    }
    // 无显式时区时与本地日期选择器一致。夏令时重叠选择较早的时刻。
    let normalized = q.replace('/', "-").replace('T', " ");
    for fmt in [
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%d %H:%M",
        "%m-%d-%Y %H:%M:%S",
    ] {
        if let Ok(value) = NaiveDateTime::parse_from_str(&normalized, fmt) {
            return Local.from_local_datetime(&value).earliest();
        }
    }
    let date = NaiveDate::parse_from_str(&normalized, "%Y-%m-%d")
        .or_else(|_| NaiveDate::parse_from_str(&normalized, "%m-%d-%Y"))
        .ok()?;
    Local
        .from_local_datetime(&date.and_hms_opt(0, 0, 0)?)
        .earliest()
}

#[uniffi::export]
pub fn time_answers(input: String, english: bool) -> SearchBatch {
    let q = input.trim();
    let d = if q.is_empty() {
        Local::now()
    } else if let Some(d) = parse(q) {
        d
    } else {
        return SearchBatch::default();
    };
    let ms = d.timestamp_millis();
    let seconds = ms.div_euclid(1000).to_string();
    let local = d.format("%Y-%m-%dT%H:%M:%S%:z").to_string();
    let utc = d
        .with_timezone(&Utc)
        .format("%a, %d %b %Y %H:%M:%S GMT")
        .to_string();
    let row = |id, title: String, zh: &str, en: &str| {
        Hit::answer(
            "time",
            id,
            "time-line",
            title,
            if english { en } else { zh },
        )
    };
    if q.is_empty() {
        return vec![
            row(
                "time-now-sec",
                seconds,
                "Unix 时间戳（秒）",
                "Unix Timestamp (sec)",
            ),
            row(
                "time-now-ms",
                ms.to_string(),
                "Unix 时间戳（毫秒）",
                "Unix Timestamp (ms)",
            ),
            row("time-now-iso", local, "本地时间（ISO）", "Local Time (ISO)"),
            row("time-now-utc", utc, "UTC 时间", "UTC Time"),
        ]
        .into();
    }
    let source = match (q.len(), q.bytes().all(|b| b.is_ascii_digit()), english) {
        (10, true, false) => format!("Unix 秒 {q}"),
        (13, true, false) => format!("Unix 毫秒 {q}"),
        (10, true, true) => format!("Unix sec {q}"),
        (13, true, true) => format!("Unix ms {q}"),
        _ => q.to_string(),
    };
    let display = d
        .format(if english {
            "%-m/%-d/%Y, %-I:%M:%S %p"
        } else {
            "%Y/%-m/%-d %H:%M:%S"
        })
        .to_string();
    vec![
        Hit::answer("time", "ts-date", "time-line", display, source),
        row(
            "ts-sec",
            seconds,
            "→ Unix 时间戳（秒）",
            "→ Unix Timestamp (sec)",
        ),
        row(
            "ts-ms",
            ms.to_string(),
            "→ Unix 时间戳（毫秒）",
            "→ Unix Timestamp (ms)",
        ),
        row("ts-iso", local, "→ 本地 ISO", "→ Local ISO"),
        row("ts-utc", utc, "→ UTC", "→ UTC"),
    ]
    .into()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn partial_year_is_utc_and_calendar_days_roll_forward() {
        assert_eq!(parse("2024"), parse("2024-01-01T00:00:00Z"));
        assert_eq!(parse("2024-02"), parse("2024-02-01T00:00:00Z"));
        assert_eq!(parse("2024-02-30"), parse("2024-03-01"));
        assert_eq!(parse("0023-01-01"), parse("1923-01-01"));
        assert_eq!(parse("2024-00-01"), parse("2023-12-01"));
    }
    #[test]
    fn times_preserve_offset_milliseconds_and_local_midnight() {
        for q in [
            "1704067200",
            "1704067200000",
            "2024-01-01T00:00:00Z",
            "2024-01-01T08:00:00+08:00",
            "Mon, 01 Jan 2024 00:00:00 GMT",
        ] {
            let results = time_answers(q.to_string(), false).hits;
            assert_eq!(results[2].title, "1704067200000");
            assert_eq!(results[4].title, "Mon, 01 Jan 2024 00:00:00 GMT");
            assert_eq!(parse(&results[3].title).unwrap().timestamp(), 1704067200);
        }
        assert!(time_answers("2024-01-01".into(), false).hits[3]
            .title
            .starts_with("2024-01-01T00:00:00"));
        assert_eq!(
            time_answers("1704067200123".into(), false).hits[1].title,
            "1704067200"
        );
        assert_eq!(time_answers(" ".into(), true).hits.len(), 4);
        for q in ["not-a-date", "123456789", "12345678901", "12345678901234"] {
            assert!(parse(q).is_none());
        }
    }
}
