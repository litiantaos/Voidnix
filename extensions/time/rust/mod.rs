use crate::launcher::{Hit, SearchBatch};
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};

// 时区切换点可能带着旧偏移解析成功。从实际时刻反查，拒绝跳过的本地时间。
fn local_time(value: NaiveDateTime) -> Option<DateTime<Local>> {
    let time = Local.from_local_datetime(&value).earliest()?;
    let actual = Local.from_utc_datetime(&time.naive_utc());
    (actual.naive_local() == value).then_some(actual)
}

fn midnight(date: NaiveDate) -> Option<DateTime<Local>> {
    local_time(date.and_hms_opt(0, 0, 0)?)
}

fn parse(q: &str) -> Option<DateTime<Local>> {
    if q.bytes().all(|b| b.is_ascii_digit()) {
        let ms = match q.len() {
            10 => q.parse::<i64>().ok()? * 1000,
            13 => q.parse::<i64>().ok()?,
            1..=4 => return midnight(NaiveDate::from_ymd_opt(q.parse().ok()?, 1, 1)?),
            _ => return None,
        };
        return Local.timestamp_millis_opt(ms).single();
    }

    if let Some((year, month)) = q.split_once('-') {
        if year.len() == 4 && month.len() == 2 {
            return midnight(NaiveDate::from_ymd_opt(
                year.parse().ok()?,
                month.parse().ok()?,
                1,
            )?);
        }
    }
    if let Ok(d) = DateTime::parse_from_rfc3339(q).or_else(|_| DateTime::parse_from_rfc2822(q)) {
        return Some(d.with_timezone(&Local));
    }
    let normalized = q.replace('/', "-").replace('T', " ");
    for fmt in [
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%d %H:%M",
        "%m-%d-%Y %H:%M:%S",
    ] {
        if let Ok(value) = NaiveDateTime::parse_from_str(&normalized, fmt) {
            return local_time(value);
        }
    }
    let date = NaiveDate::parse_from_str(&normalized, "%Y-%m-%d")
        .or_else(|_| NaiveDate::parse_from_str(&normalized, "%m-%d-%Y"))
        .ok()?;
    midnight(date)
}

fn now() -> DateTime<Local> {
    #[cfg(feature = "fixtures")]
    if *crate::fixtures::VISUAL {
        return Local.timestamp_millis_opt(1_704_067_200_123).unwrap();
    }
    Local::now()
}

#[uniffi::export]
pub fn time_answers(input: String, english: bool) -> SearchBatch {
    let q = input.trim();
    let d = if q.is_empty() {
        now()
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
    fn partial_dates_start_at_local_midnight_and_keep_the_literal_year() {
        for (input, expected) in [
            ("2024", "2024-01-01"),
            ("2024-02", "2024-02-01"),
            ("2024-02-29", "2024-02-29"),
            ("23", "0023-01-01"),
            ("0023-01", "0023-01-01"),
            ("0000-01-01", "0000-01-01"),
            ("0099-12-31", "0099-12-31"),
        ] {
            let date = parse(input).unwrap();
            assert_eq!(
                date.format("%Y-%m-%dT%H:%M:%S").to_string(),
                format!("{expected}T00:00:00"),
                "{input}"
            );
            assert_eq!(Some(date), parse(expected));
        }
    }

    #[test]
    fn invalid_calendar_dates_never_roll_over() {
        for input in [
            "2024-00",
            "2024-13",
            "2024-00-01",
            "2024-13-01",
            "2024-03-00",
            "2024-02-30",
            "2023-02-29",
            "2024/02/30",
            "2024-02-30 10:00",
            "2024-02-30T00:00:00Z",
        ] {
            assert!(parse(input).is_none(), "{input}");
        }
    }

    #[test]
    fn explicit_offsets_distinguish_a_repeated_hour() {
        let first = parse("2024-11-03T01:30:00-04:00").unwrap();
        let second = parse("2024-11-03T01:30:00-05:00").unwrap();
        assert_eq!(second - first, chrono::Duration::hours(1));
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
