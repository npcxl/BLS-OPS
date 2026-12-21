//! One renderer for the in-app preview, the SMTP queue and manual test messages.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use std::net::IpAddr;

pub(super) const LOGO: &[u8] = include_bytes!("../../../icons/128x128.png");
const TEMPLATE: &str = include_str!("../../../../scripts/security/openresty/mail.html");
const SIGNALS: &str = include_str!("../../../../scripts/security/openresty/mail_signals.json");

#[derive(Clone, Copy)]
enum Tone {
    Red,
    Orange,
    Blue,
    Green,
}

pub(super) struct Notice {
    area: &'static str,
    tone: Tone,
    badge: &'static str,
    title: String,
    summary: &'static str,
    fields: Vec<(&'static str, String)>,
    note: &'static str,
}

fn local_time(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|v| {
            v.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M:%S %:z")
                .to_string()
        })
        .unwrap_or_else(|| "未记录".into())
}

fn source_ip(value: &str, full: bool) -> Option<String> {
    let ip = value.parse::<IpAddr>().ok()?;
    Some(match ip {
        _ if full => ip.to_string(),
        IpAddr::V4(v) => {
            let [a, b, c, _] = v.octets();
            format!("{a}.{b}.{c}.*")
        }
        IpAddr::V6(v) => {
            let [a, b, c, ..] = v.segments();
            format!("{a:x}:{b:x}:{c:x}:…")
        }
    })
}

pub(super) fn test_notice(full: bool) -> Notice {
    Notice {
        area: "安全中心",
        tone: Tone::Blue,
        badge: "测试邮件",
        title: "邮件通知测试".into(),
        summary: "这封邮件用于验证通知渠道。以下为模拟数据，未触发真实告警。",
        fields: vec![
            ("服务器", "示例服务器 · demo-web".into()),
            ("事件类型", "SSH 认证失败".into()),
            ("来源 IP", source_ip("192.0.2.42", full).unwrap()),
            ("发生次数", "20 次".into()),
            ("发送时间", local_time(AppDb::now())),
        ],
        note: "如果你已收到这封邮件，说明本次投递成功。可在 Work 的安全中心管理通知渠道。",
    }
}

pub(super) fn incident(c: &Connection, id: &str, full: bool) -> Result<Notice> {
    let labels: Value = serde_json::from_str(SIGNALS)?;
    let result=c.query_row(
        "SELECT coalesce(nullif(s.name,''),i.server_id),i.signal,i.address,i.basis,i.count,i.last_seen,i.severity,i.status,i.site
         FROM security_incident i LEFT JOIN servers s ON s.id=i.server_id WHERE i.id=?1",
        [id], |r|{
            let signal:String=r.get(1)?;
            let count:i64=r.get(4)?;
            let recovered=r.get::<_,String>(7)?=="recovered";
            let (tone,badge)=match (recovered,r.get::<_,i64>(6)?) {
                (true,_) => (Tone::Green,"已恢复"),
                (_,1) => (Tone::Red,"P1 · 紧急"),
                (_,2) => (Tone::Orange,"P2 · 重要"),
                _ => (Tone::Blue,"P3 · 提醒"),
            };
            let database=signal.starts_with("database_");
            let mut fields=vec![(if database {"数据库连接"} else {"服务器"},r.get::<_,String>(0)?)];
            let target:String=r.get(8)?;
            let service=matches!(signal.as_str(),"nginx_inactive"|"systemd_inactive"|"container_unstable"|"container_unhealthy"|"container_stopped"|"container_exit"|"pod_crashloop"|"pod_image_pull"|"pod_failed"|"node_not_ready");
            if database { fields.push(("指标",target)); } else if service && !target.is_empty() { fields.push(("服务对象",target)); }
            if let Some(ip)=source_ip(&r.get::<_,String>(2)?,full) {
                let name=if r.get::<_,String>(3)?=="unverified" {"IP（未核实）"} else {"来源 IP"};
                fields.push((name,ip));
            }
            fields.extend([
                ("发生次数",format!("至少 {count} 次")),
                ("最近观测",local_time(r.get(5)?)),
                ("事件编号",id.into()),
            ]);
            Ok(Notice{
                area:"安全中心",tone,badge,
                title:if database && recovered {"数据库指标已恢复"} else if signal=="database_collection" {"数据库采集失败"} else if database {"数据库指标超限"} else if recovered && service {"服务异常已解除"} else if recovered {"日志采集已恢复"} else {labels[&signal].as_str().unwrap_or("安全事件提醒")}.into(),
                summary:if signal=="database_collection" && !recovered {"采集连续失败，数据库状态未知，请检查连接和权限。"} else if database && !recovered {"连续两次采样达到阈值。"} else if recovered && (service || database) {"连续两次检查未再发现该异常。"} else if recovered {"值守任务已重新读到日志。"} else if service {"连续两次只读检查发现同一服务异常，请核对运行状态。"} else {"值守任务检测到异常，请在安全中心核对事件详情。"},
                fields,
                note:if database {"请在安全中心核对读数和阈值。"} else if service {"请在 Work 的安全中心核对检查结果。值守不会自动重启服务。"} else if recovered {"可在 Work 的安全中心查看中断期间的采集记录。"} else {"请结合原始日志判断影响范围，单条告警无法证明入侵成功。"},
            })
        })?;
    Ok(result)
}

// Use only the whitelisted fields from the queued snapshot. A recurring job
// can already have a new status and due date when SMTP delivery starts.
fn automation(c: &Connection, id: &str, summary: &str, phase: &str) -> Result<Notice> {
    let field = |name: &str| {
        summary
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .unwrap_or("")
    };
    let server = field("服务器编号 ");
    let name = c
        .query_row("SELECT name FROM servers WHERE id=?1", [server], |r| {
            r.get::<_, String>(0)
        })
        .optional()?
        .unwrap_or_else(|| server.into());
    let kind = match field("类型 ") {
        "check" => "巡检",
        "deploy" => "部署",
        _ => "自动化",
    };
    let (tone, badge, status) = match phase {
        "Automation success" => (Tone::Green, "执行成功", "已完成"),
        "Automation failed" => (Tone::Red, "执行失败", "执行失败"),
        "Automation missed" => (Tone::Orange, "错过执行", "未按时执行"),
        "Automation cancelled" => (Tone::Blue, "已取消", "已取消"),
        _ => (Tone::Orange, "待核实", "结果待核实"),
    };
    Ok(Notice {
        area: "自动化任务",
        tone,
        badge,
        title: format!("{kind}任务{status}"),
        summary: "请在 Work 的自动化任务中查看运行记录。",
        fields: vec![
            ("服务器", name),
            ("计划时间", field("计划时间 ").into()),
            ("任务编号", id.into()),
        ],
        note: "邮件仅包含任务摘要，命令、执行输出和模型回复保留在应用内。",
    })
}

pub(super) fn queued(c: &Connection, job: &str, full: bool) -> Result<Notice> {
    let (owner, event, phase, summary): (String, String, String, String) = c.query_row(
        "SELECT owner,event,phase,summary FROM notify_job WHERE id=?1",
        [job],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )?;
    if owner == "automation" {
        automation(c, &event, &summary, &phase)
    } else {
        incident(c, &event, full)
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

impl Notice {
    fn subject(&self) -> String {
        format!("[OPS Works] {} · {}", self.badge, self.title)
    }

    fn plain(&self) -> String {
        let mut body = format!(
            "OPS Works · {}\r\n{} · {}\r\n{}\r\n\r\n",
            self.area, self.badge, self.title, self.summary
        );
        for (k, v) in &self.fields {
            body.push_str(&format!("{k}  {v}\r\n"));
        }
        format!("{body}\r\n{}", self.note)
    }

    fn html(&self, logo: &str) -> String {
        let (tone, tint) = match self.tone {
            Tone::Red => ("#b42318", "#fff0ee"),
            Tone::Orange => ("#984709", "#fff3df"),
            Tone::Blue => ("#1756aa", "#eaf3ff"),
            Tone::Green => ("#13744c", "#e6f7ef"),
        };
        let (before, rest) = TEMPLATE.split_once("<!--row-->").unwrap();
        let (row, after) = rest.split_once("<!--/row-->").unwrap();
        let mut html = before
            .replace("{{logo}}", logo)
            .replace("{{area}}", self.area)
            .replace("{{tone}}", tone)
            .replace("{{tint}}", tint)
            .replace("{{badge}}", self.badge)
            .replace("{{summary}}", self.summary)
            .replace("{{title}}", &escape(&self.title));
        for (key, value) in &self.fields {
            html.push_str(
                &row.replace("{{key}}", key)
                    .replace("{{value}}", &escape(value)),
            );
        }
        html.push_str(&after.replace("{{note}}", self.note));
        html
    }

    // Keep each RFC 2047 encoded word below 75 characters without splitting UTF-8.
    fn encoded_subject(&self) -> String {
        let subject = self.subject();
        let mut rest = subject.as_str();
        let mut words = Vec::new();
        while !rest.is_empty() {
            let mut n = rest.len().min(42);
            while !rest.is_char_boundary(n) {
                n -= 1;
            }
            words.push(format!("=?UTF-8?B?{}?=", STANDARD.encode(&rest[..n])));
            rest = &rest[n..];
        }
        words.join("\r\n ")
    }

    pub(super) fn message(&self, sender: &str, recipient: &str, host: &str, id: &str) -> String {
        let boundary = uid();
        let cid = format!("logo-{boundary}@ops.works");
        let plain = base64_lines(self.plain().as_bytes());
        let html = base64_lines(self.html(&format!("cid:{cid}")).as_bytes());
        let png = base64_lines(LOGO);
        let date = chrono::Utc::now().to_rfc2822();
        let subject = self.encoded_subject();
        format!("Date: {date}\r\nFrom: OPS Works <{sender}>\r\nTo: {recipient}\r\nSubject: {subject}\r\n\
            Message-ID: <{id}@{host}>\r\nMIME-Version: 1.0\r\n\
            Content-Type: multipart/alternative; boundary=\"alt-{boundary}\"\r\n\r\n\
            --alt-{boundary}\r\nContent-Type: text/plain; charset=UTF-8\r\nContent-Transfer-Encoding: base64\r\n\r\n{plain}\r\n\
            --alt-{boundary}\r\nContent-Type: multipart/related; type=\"text/html\";\r\n boundary=\"rel-{boundary}\"\r\n\r\n\
            --rel-{boundary}\r\nContent-Type: text/html; charset=UTF-8\r\nContent-Transfer-Encoding: base64\r\n\r\n{html}\r\n\
            --rel-{boundary}\r\nContent-Type: image/png; name=\"ops-works.png\"\r\nContent-ID: <{cid}>\r\n\
            Content-Disposition: inline; filename=\"ops-works.png\"\r\nContent-Transfer-Encoding: base64\r\n\r\n{png}\r\n\
            --rel-{boundary}--\r\n--alt-{boundary}--\r\n")
    }
}

fn base64_lines(data: &[u8]) -> String {
    data.chunks(57)
        .map(|part| STANDARD.encode(part))
        .collect::<Vec<_>>()
        .join("\r\n")
}

#[tauri::command]
pub fn security_mail_preview(
    state: State<'_, AppState>,
    incident_id: Option<String>,
) -> Result<Value, String> {
    ipc((|| {
        let c = state.db.open()?;
        let full = mail::config(&c)?.is_some_and(|(cfg, _)| cfg.include_ip);
        let view = match incident_id {
            Some(id) => incident(&c, &id, full)?,
            None => test_notice(full),
        };
        let html = view.html(&format!("data:image/png;base64,{}", STANDARD.encode(LOGO)));
        Ok(json!({"subject":view.subject(),"html":html}))
    })())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn multipart_logo_and_safe_preview() {
        let view = test_notice(false);
        let msg = view.message(
            "from@example.invalid",
            "to@example.invalid",
            "example.invalid",
            "test",
        );
        assert!(msg.contains("multipart/alternative") && msg.contains("multipart/related"));
        let cid = msg
            .split_once("Content-ID: <")
            .unwrap()
            .1
            .split('>')
            .next()
            .unwrap();
        let parts: Vec<_> = msg
            .split("Content-Transfer-Encoding: base64\r\n\r\n")
            .skip(1)
            .map(|s| {
                let payload = s.split_once("\r\n--").unwrap().0;
                assert!(payload.lines().all(|s| s.len() <= 76));
                STANDARD.decode(payload.replace("\r\n", "")).unwrap()
            })
            .collect();
        assert_eq!(parts[0], view.plain().as_bytes());
        assert_eq!(parts[1], view.html(&format!("cid:{cid}")).as_bytes());
        assert_eq!(parts[2], LOGO);
        assert!(LOGO.starts_with(b"\x89PNG"));
        assert!(!view.html("x").contains("{{"));
        assert!(view.plain().contains("模拟数据"));
        assert!(view
            .encoded_subject()
            .lines()
            .all(|line| line.trim().len() <= 75));
        if let Some(dir) = std::env::var_os("OPS_MAIL_TEST_OUT") {
            let dir = std::path::PathBuf::from(dir);
            std::fs::write(dir.join("test.eml"), msg).unwrap();
            std::fs::write(
                dir.join("test.html"),
                view.html(&format!("data:image/png;base64,{}", STANDARD.encode(LOGO))),
            )
            .unwrap();
        }
    }

    #[test]
    fn alert_preview_escapes_names_and_masks_ips() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(include_str!("../../db/security.sql"))
            .unwrap();
        c.execute_batch("CREATE TABLE servers(id TEXT,name TEXT); INSERT INTO servers VALUES('s','<img onerror=bad> & test');
        INSERT INTO security_incident(id,watch_id,server_id,signal,address,basis,site,route,first_seen,last_seen,count,severity,status,evidence)
        VALUES('i','w','s','ssh_failure','192.0.2.7','unverified','','',0,1700000000000,25,2,'open','[]')").unwrap();
        let view = incident(&c, "i", false).unwrap();
        assert!(view.subject().contains("SSH 认证失败"));
        let html = view.html("cid:test");
        assert!(html.contains("&lt;img") && !html.contains("<img onerror"));
        assert!(html.contains("192.0.2.*") && !html.contains("192.0.2.7"));
        assert!(incident(&c, "i", true)
            .unwrap()
            .plain()
            .contains("192.0.2.7"));
        assert_eq!(source_ip("2001:db8:1::33", false).unwrap(), "2001:db8:1:…");
        for (level, color) in [(1, "#b42318"), (2, "#984709"), (3, "#1756aa")] {
            c.execute("UPDATE security_incident SET severity=?1", [level])
                .unwrap();
            assert!(incident(&c, "i", false).unwrap().html("x").contains(color));
        }
        c.execute("UPDATE security_incident SET status='recovered'", [])
            .unwrap();
        assert!(incident(&c, "i", false)
            .unwrap()
            .html("x")
            .contains("#13744c"));
        let job = automation(
            &c,
            "a",
            "服务器编号 s\n类型 check\n执行输出 secret\n计划时间 10:00",
            "Automation failed",
        )
        .unwrap();
        assert!(job.plain().contains("巡检任务执行失败"));
        assert!(!job.plain().contains("secret"));
    }
}
