//! Five-field local wall-clock schedules for read-only inspections.
//! Do not delegate strings to a shell or change the server's crontab.
use anyhow::{bail, ensure, Result};
use chrono::{Datelike, Local, TimeZone};

struct Field {
    values: Vec<u32>,
    wildcard: bool,
}

fn number(s: &str, lo: u32, hi: u32) -> Result<u32> {
    ensure!(
        !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()),
        "Cron 需要数字"
    );
    let n: u32 = s.parse()?;
    ensure!((lo..=hi).contains(&n), "Cron 数值应在 {lo} 到 {hi} 之间");
    Ok(n)
}
impl Field {
    fn parse(s: &str, lo: u32, hi: u32) -> Result<Self> {
        let mut values = Vec::new();
        for item in s.split(',') {
            let (base, step) = if let Some((range, n)) = item.split_once('/') {
                (range, number(n, 1, hi - lo + 1)?)
            } else {
                (item, 1)
            };
            let (a, b) = if base == "*" {
                (lo, hi)
            } else if let Some((a, b)) = base.split_once('-') {
                (number(a, lo, hi)?, number(b, lo, hi)?)
            } else {
                let n = number(base, lo, hi)?;
                ensure!(!item.contains('/'), "步长前应填写范围或 *");
                (n, n)
            };
            ensure!(a <= b, "Cron 范围起点不能大于终点");
            values.extend((a..=b).step_by(step as usize));
        }
        values.sort_unstable();
        values.dedup();
        Ok(Self {
            values,
            wildcard: s.starts_with('*'),
        })
    }
}

pub(crate) fn next(expression: &str, after: i64) -> Result<i64> {
    next_in(expression, after, &Local)
}
fn next_in<T: TimeZone>(expression: &str, after: i64, tz: &T) -> Result<i64> {
    ensure!(expression.len() <= 120, "Cron 表达式过长");
    let parts: Vec<_> = expression.split_whitespace().collect();
    ensure!(parts.len() == 5, "Cron 需要 5 项，依次为分、时、日、月、周");
    let minutes = Field::parse(parts[0], 0, 59)?;
    let hours = Field::parse(parts[1], 0, 23)?;
    let days = Field::parse(parts[2], 1, 31)?;
    let months = Field::parse(parts[3], 1, 12)?;
    let weekdays = Field::parse(parts[4], 0, 7)?;
    let start = tz
        .timestamp_opt(after, 0)
        .single()
        .ok_or_else(|| anyhow::anyhow!("时间超出范围"))?;
    let today = start.date_naive();
    for date in today.iter_days().take(366 * 8 + 1) {
        if !months.values.contains(&date.month()) {
            continue;
        }
        let day = days.values.contains(&date.day());
        let dow = date.weekday().num_days_from_sunday();
        let week = weekdays.values.contains(&dow) || (dow == 0 && weekdays.values.contains(&7));
        // Vixie cron treats two restricted day fields as alternatives.
        if !(if days.wildcard || weekdays.wildcard {
            day && week
        } else {
            day || week
        }) {
            continue;
        }
        for &h in &hours.values {
            for &m in &minutes.values {
                let Some(candidate) = date.and_hms_opt(h, m, 0) else {
                    continue;
                };
                if candidate <= start.naive_local() {
                    continue;
                }
                // Skip nonexistent times and take only the first occurrence during DST fallback.
                if let Some(at) = tz
                    .from_local_datetime(&candidate)
                    .earliest()
                    .filter(|t| t.timestamp() > after)
                {
                    return Ok(at.timestamp());
                }
            }
        }
    }
    bail!("Cron 没有可执行的日期，请检查月份和日期")
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    fn ts(d: u32, h: u32, m: u32) -> i64 {
        Utc.with_ymd_and_hms(2026, 12, d, h, m, 0)
            .unwrap()
            .timestamp()
    }
    #[test]
    fn cron_next_skips_missed_slots_and_preserves_weekdays() {
        assert_eq!(
            next_in("*/15 8-17 * * 1-5", ts(25, 17, 45), &Utc).unwrap(),
            ts(28, 8, 0)
        );
        assert_eq!(
            next_in("0,30 9 * 12 7", ts(27, 9, 0), &Utc).unwrap(),
            ts(27, 9, 30)
        );
        assert_eq!(
            next_in("0 9 25 * 1", ts(25, 9, 0), &Utc).unwrap(),
            ts(28, 9, 0)
        );
        assert_eq!(
            next_in("0 9 25 * 1", ts(24, 9, 0), &Utc).unwrap(),
            ts(25, 9, 0)
        );
    }
    #[test]
    fn cron_invalid_or_impossible_schedules_never_run() {
        for v in [
            "@daily",
            "*/0 * * * *",
            "0 0 31 2 *",
            "60 * * * *",
            "* * * * 2-1",
            "* * * * * cmd",
            "0 12 * * MON",
        ] {
            assert!(next_in(v, ts(15, 0, 0), &Utc).is_err(), "{v}");
        }
    }
}
