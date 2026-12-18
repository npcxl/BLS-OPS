use super::*;
use crate::commands::security::notify;
use chrono::{Datelike, Days, Local, Months, TimeZone, Weekday};

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Schedule {
    pub frequency: String,
    pub minutes: i64,
    pub until: i64,
    pub anchor: i64,
}
impl Schedule {
    pub fn repeating(&self) -> bool {
        !matches!(self.frequency.as_str(), "" | "once")
    }
    pub fn validate(&self, due: i64) -> Result<()> {
        let date = Local
            .timestamp_millis_opt(due)
            .single()
            .context("执行时间无效")?;
        ensure!(
            matches!(
                self.frequency.as_str(),
                "" | "once" | "interval" | "daily" | "weekdays" | "weekly" | "monthly"
            ),
            "不支持的重复方式"
        );
        ensure!(
            self.frequency != "interval" || (5..=10080).contains(&self.minutes),
            "间隔应为 5 至 10080 分钟"
        );
        ensure!(
            self.frequency != "weekdays" || !matches!(date.weekday(), Weekday::Sat | Weekday::Sun),
            "首次执行时间应为周一至周五"
        );
        ensure!(
            self.until == 0 || self.until >= due,
            "结束时间不能早于首次执行"
        );
        Ok(())
    }
    fn next(&self, due: i64, now: i64) -> Option<i64> {
        if !self.repeating() {
            return None;
        }
        let after = now.max(due);
        let next = if self.frequency == "interval" {
            let step = self.minutes.clamp(5, 10080) * 60000;
            due.checked_add(((after - due) / step + 1).checked_mul(step)?)?
        } else {
            let anchor = Local.timestamp_millis_opt(self.anchor).single()?;
            let today = Local.timestamp_millis_opt(after).single()?.date_naive();
            let mut next = None;
            // Calendar calculations preserve local wall time and skip missing DST times.
            for step in 0..63 {
                let day = today.checked_add_days(Days::new(step))?;
                let matches = match self.frequency.as_str() {
                    "daily" => true,
                    "weekdays" => !matches!(day.weekday(), Weekday::Sat | Weekday::Sun),
                    "weekly" => day.weekday() == anchor.weekday(),
                    "monthly" => {
                        let last = day
                            .with_day(1)?
                            .checked_add_months(Months::new(1))?
                            .pred_opt()?
                            .day();
                        day.day() == last.min(anchor.day())
                    }
                    _ => false,
                };
                if !matches {
                    continue;
                }
                if let Some(d) = Local
                    .from_local_datetime(&day.and_time(anchor.time()))
                    .earliest()
                {
                    if d.timestamp_millis() > after {
                        next = Some(d.timestamp_millis());
                        break;
                    }
                }
            }
            next?
        };
        (self.until == 0 || next <= self.until).then_some(next)
    }
}

pub(super) fn prepare(spec: &mut Spec, due: i64, conn: &Connection) -> Result<()> {
    spec.schedule.anchor = due;
    spec.schedule.validate(due)?;
    ensure!(
        !spec.schedule.repeating() || spec.kind == "check",
        "发布任务需要逐次确认"
    );
    ensure!(
        matches!(spec.notify.as_str(), "" | "off" | "errors" | "all"),
        "通知策略无效"
    );
    if matches!(spec.notify.as_str(), "errors" | "all") {
        ensure!(!spec.channels.is_empty(), "请选择至少一个通知渠道");
        notify::validate_routes(conn, &spec.channels)?;
    }
    Ok(())
}

// Called exactly once while the same transaction owns the terminal transition.
pub(super) fn completed(conn: &Connection, job: &WorkAutomation) -> Result<()> {
    let s = &job.spec;
    if s.notify == "all" || (s.notify == "errors" && job.status != "success") {
        // Never forward prompts, command output, repo addresses or model replies.
        let summary = format!(
            "任务编号 {}\n服务器编号 {}\n类型 {}\n状态 {}\n计划时间 {}",
            job.id,
            s.server_id,
            s.kind,
            job.status,
            Local
                .timestamp_millis_opt(job.due_at)
                .single()
                .map(|d| d.to_rfc3339())
                .unwrap_or_default()
        );
        notify::queue(
            conn,
            &s.channels,
            "automation",
            &job.id,
            &format!("Automation {}", job.status),
            &summary,
            &job.id,
        )?;
    }
    if s.kind == "check" && matches!(job.status.as_str(), "success" | "failed" | "missed") {
        if let Some(next) = s.schedule.next(job.due_at, AppDb::now()) {
            conn.execute("INSERT INTO work_automations (id,server_id,spec,binding,status,due_at,revision,result,updated_at)
                VALUES (?1,?2,?3,?4,'scheduled',?5,1,'',?6)",
                params![uuid::Uuid::new_v4().to_string(),s.server_id,serde_json::to_string(s)?,job.binding,next,AppDb::now()])?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(m: u32, d: u32) -> i64 {
        Local
            .with_ymd_and_hms(2026, m, d, 9, 30, 0)
            .single()
            .unwrap()
            .timestamp_millis()
    }
    #[test]
    fn skip_missed_preserve_anchor() {
        let mut s = Schedule {
            frequency: "monthly".into(),
            anchor: at(1, 31),
            ..Default::default()
        };
        assert_eq!(s.next(at(1, 31), at(2, 1)), Some(at(2, 28)));
        assert_eq!(s.next(at(2, 28), at(3, 1)), Some(at(3, 31)));
        s.frequency = "weekdays".into();
        assert_eq!(s.next(at(1, 30), at(1, 30)), Some(at(2, 2)));
        s.frequency = "interval".into();
        s.minutes = 15;
        assert_eq!(s.next(10000, 1900000), Some(2710000));
        s.until = 2000000;
        assert_eq!(s.next(10000, 1900000), None);
    }
}
