//! Parse the times the UI can actually schedule. Relative delays start at confirmation.
use anyhow::{bail, ensure, Result};
use chrono::{DateTime, Days, Local, TimeZone};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Start {
    Delay(i64),
    At(i64),
}

impl Start {
    pub fn due(&self, now: i64) -> Result<i64> {
        match *self {
            Self::Delay(n) if (0..=525600).contains(&n) => Ok(now + n * 60),
            Self::At(t) if t > now => Ok(t),
            _ => bail!("计划时间已过或超出范围，请重新填写时间"),
        }
    }
    pub fn label(&self) -> String {
        match *self {
            Self::Delay(0) => "确认后立即执行".into(),
            Self::Delay(n) => format!("确认后 {n} 分钟"),
            Self::At(t) => format!("{} · 本机时间", super::super::clock(t)),
        }
    }
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct Timing {
    pub start: Option<Start>,
    pub every: Option<i64>,
}
fn number(s: &str) -> Option<i64> {
    if let Ok(n) = s.parse() {
        return Some(n);
    }
    let digit = |c| {
        "零一二三四五六七八九"
            .chars()
            .position(|s| s == c)
            .map(|i| i as i64)
    };
    let s = s.replace('两', "二");
    if let Some((a, b)) = s.split_once('十') {
        let tens = if a.is_empty() {
            1
        } else {
            digit(a.chars().next()?)?
        };
        let ones = if b.is_empty() {
            0
        } else {
            digit(b.chars().next()?)?
        };
        if a.chars().count() > 1 || b.chars().count() > 1 {
            return None;
        }
        return Some(tens * 10 + ones);
    }
    (s.chars().count() == 1)
        .then(|| digit(s.chars().next()?))
        .flatten()
}
static REL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(每隔|每|延迟|推迟|in |every )?\s*([0-9零一二两三四五六七八九十]+|半)\s*(分钟|分鍾|小时|天|minutes?|hours?|mins?)\s*(后|以后|之后)?").unwrap()
});
static ABS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(今天|明天|后天|每天|每日|今晚)?\s*(上午|下午|晚上|中午|早上|凌晨)?\s*([0-9零一二两三四五六七八九十]+)\s*(?:点(?:钟)?\s*(半|[0-9零一二两三四五六七八九十]+分?)?|[:：]([0-9]{2}))").unwrap()
});
static UNSUPPORTED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(星期|每周|每月|周[一二三四五六日末]|工作日|下周|每年|秒后|\d+月\d+|[0-9]{1,4}[-/][0-9]{1,2}[-/][0-9]{1,2}|[0-9][.][0-9]+ *(小时|分钟)|\d+小时[零一二三四五六七八九十0-9]+分|小时半)").unwrap()
});
pub(super) fn looks_scheduled(text: &str) -> bool {
    let t = text.replace(' ', "");
    let future = REL
        .captures_iter(text)
        .any(|c| c.get(1).is_some() || c.get(4).is_some());
    if future
        || [
            "每天",
            "每日",
            "每小时",
            "每个小时",
            "每周",
            "每月",
            "确认后立即",
        ]
        .iter()
        .any(|s| t.contains(s))
    {
        return true;
    }
    ABS.find_iter(&t).any(|m| {
        let tail = &t[m.end()..];
        !tail.starts_with('的')
            && !tail.starts_with("之前的")
            && !tail.starts_with("以来")
            && (m.start() == 0
                || [
                    "今天", "明天", "后天", "今晚", "上午", "下午", "晚上", "中午", "凌晨", "早上",
                ]
                .iter()
                .any(|f| m.as_str().starts_with(f))
                || ["发布", "执行", "安排", "部署", "检查", "巡检"]
                    .iter()
                    .any(|s| tail.starts_with(s)))
    })
}
pub fn parse(text: &str, now: DateTime<Local>) -> Result<Timing> {
    if UNSUPPORTED.is_match(text) {
        bail!("请换成明确的间隔分钟数或今天、明天的具体时刻")
    }
    let mut timing = Timing::default();
    if [
        "立即执行",
        "现在执行",
        "立即开始",
        "马上执行",
        "立刻执行",
        "立即发布",
        "现在发布",
        "确认后立即",
    ]
    .iter()
    .any(|s| text.contains(s))
    {
        timing.start = Some(Start::Delay(0));
    }
    if text.contains("仅一次") || text.contains("只执行一次") {
        timing.every = Some(0)
    }
    for cap in REL.captures_iter(text) {
        let mode = cap.get(1).map_or("", |s| s.as_str().trim());
        if mode.is_empty() && cap.get(4).is_none() {
            continue;
        }
        let unit = match cap[3].to_ascii_lowercase().as_str() {
            "小时" | "hour" | "hours" => 60,
            "天" => 1440,
            _ => 1,
        };
        let minutes = if &cap[2] == "半" && unit > 1 {
            unit / 2
        } else {
            number(&cap[2])
                .and_then(|n| n.checked_mul(unit))
                .ok_or_else(|| anyhow::anyhow!("请填写有效的分钟数"))?
        };
        ensure!((0..=525600).contains(&minutes), "请填写一年以内的分钟数");
        if mode.starts_with('每') || mode.eq_ignore_ascii_case("every") {
            ensure!(
                minutes > 0 && timing.every.is_none() && cap.get(4).is_none(),
                "请明确一个重复间隔"
            );
            timing.every = Some(minutes)
        } else {
            ensure!(timing.start.is_none(), "有多个执行时间，请确认首次执行时间");
            timing.start = Some(Start::Delay(minutes));
        }
    }
    for cap in ABS.captures_iter(text) {
        ensure!(timing.start.is_none(), "有多个执行时间，请确认首次执行时间");
        let date = cap.get(1).map_or("", |s| s.as_str());
        let part = cap.get(2).map_or("", |s| s.as_str());
        let mut h = number(&cap[3]).unwrap_or(100);
        let m = match cap.get(4).or_else(|| cap.get(5)).map(|s| s.as_str()) {
            None => 0,
            Some("半") => 30,
            Some(s) => number(s.trim_end_matches('分')).unwrap_or(100),
        };
        if date == "今晚" || matches!(part, "下午" | "中午" | "晚上") {
            if h < 12 {
                h += 12
            }
        } else if part == "凌晨" && h == 12 {
            h = 0
        }
        ensure!(
            (0..24).contains(&h) && (0..60).contains(&m),
            "请填写有效时间，例如明天 17:30"
        );
        let daily = matches!(date, "每天" | "每日");
        if daily {
            ensure!(timing.every.is_none(), "请明确一个重复间隔");
            timing.every = Some(1440)
        }
        let at = |day| {
            let dt = now
                .date_naive()
                .checked_add_days(Days::new(day))?
                .and_hms_opt(h as u32, m as u32, 0)?;
            Local.from_local_datetime(&dt).single()
        };
        let mut dt = at(match date {
            "明天" => 1,
            "后天" => 2,
            _ => 0,
        });
        if daily && dt.is_some_and(|t| t <= now) {
            dt = at(1)
        }
        let when = dt
            .filter(|t| *t > now)
            .ok_or_else(|| anyhow::anyhow!("该时刻已过或无法确定，请指定新的时间"))?;
        timing.start = Some(Start::At(when.timestamp()));
    }
    if timing.every.is_none() && (text.contains("每天") || text.contains("每日")) {
        timing.every = Some(1440);
    }
    if timing.every.is_none() && (text.contains("每小时") || text.contains("每个小时")) {
        timing.every = Some(60)
    }
    Ok(timing)
}
#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Timelike;
    #[test]
    fn local_time_and_chinese_numerals() {
        let now = Local.with_ymd_and_hms(2026, 4, 4, 12, 5, 0).unwrap();
        let Some(Start::At(t)) = parse("今天下午五点半发布", now).unwrap().start else {
            panic!()
        };
        let local = Local.timestamp_opt(t, 0).unwrap();
        assert_eq!((local.hour(), local.minute()), (17, 30));
        assert!(parse("今天 11:30", now).is_err());
        assert!(parse("明天 11:30", now).is_ok());
        assert_eq!(
            parse("十五分钟后检查，此后每半小时检查一次", now).unwrap(),
            Timing {
                start: Some(Start::Delay(15)),
                every: Some(30)
            }
        );
        assert_eq!(
            parse("每 15 分钟查看最近 5 分钟的异常", now).unwrap().every,
            Some(15)
        );
        assert_eq!(Start::Delay(15).due(120).unwrap(), 1020);
        assert!(parse("每周一早上八点", now).is_err());
        assert!(parse("5分钟后或10分钟后", now).is_err());
        assert!(parse("1.5小时后", now).is_err());
        assert!(parse("每0分钟", now).is_err());
    }
}
