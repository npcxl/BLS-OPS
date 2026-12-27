//! Decode only the two built-in sample formats. Keep the stored report intact.
#[derive(Debug)]
pub(super) struct Disk {
    pub device: String,
    pub mount: String,
    pub used: String,
    pub total: String,
    pub free: String,
    pub percent: u32,
}
#[derive(Debug, Default)]
pub(super) struct Inspection {
    pub partial: bool,
    pub load: Option<[f32; 3]>,
    pub uptime: Option<String>,
    pub security: bool,
    pub failed: Vec<String>,
    pub ssh: Option<u32>,
    pub web: Option<[u32; 3]>,
    pub disks: Vec<Disk>,
    pub memory: Option<(String, String, String)>,
    pub processes: Vec<(String, String, String)>,
}
fn load(input: &str) -> Option<[f32; 3]> {
    let mut values = input
        .split([',', ' '])
        .filter(|s| !s.is_empty())
        .map(|s| s.parse::<f32>().ok().filter(|v| v.is_finite() && *v >= 0.));
    Some([values.next()??, values.next()??, values.next()??])
}
fn disk(line: &str) -> Option<Disk> {
    let mut parts = line.split_whitespace();
    let [device, total, used, free] = [parts.next()?, parts.next()?, parts.next()?, parts.next()?];
    let percent = parts.next()?.strip_suffix('%')?.parse().ok()?;
    let mount = parts.collect::<Vec<_>>().join(" ");
    mount.starts_with('/').then(|| Disk {
        device: device.into(),
        mount,
        used: used.into(),
        total: total.into(),
        free: free.into(),
        percent,
    })
}
fn web(input: &str) -> Option<[u32; 3]> {
    let words = input.split_whitespace().collect::<Vec<_>>();
    let ["5xx", errors, "401/403", denied, "疑似异常参数", suspect] = words.as_slice() else {
        return None;
    };
    Some([
        errors.parse().ok()?,
        denied.parse().ok()?,
        suspect.parse().ok()?,
    ])
}
impl Inspection {
    pub fn parse(text: &str) -> Option<Self> {
        let clean = text.replace("\r\n", "\n");
        let mut body = clean.trim();
        let partial = body.starts_with("部分数据未采集\n");
        if partial {
            let idx = body
                .find("\n系统运行\n")
                .or_else(|| body.find("\n负载  "))?;
            body = &body[idx + 1..];
        }
        let mut result = Self {
            partial,
            ..Self::default()
        };
        let (overview, fs) = body.split_once("\n文件系统\n")?;
        let mut volumes = fs;
        if let Some(status) = overview.strip_prefix("系统运行\n") {
            result.security = true;
            let (up, rest) = status.split_once("\n失败的服务\n")?;
            let (services, rest) = rest.split_once("\n最近 15 分钟 SSH 失败登录次数\n")?;
            let (ssh, sample) = rest.split_once("\nWeb 请求抽样 · 最近 3000 条\n")?;
            if let Some((prefix, avg)) = up.split_once("load average:") {
                result.load = load(avg.trim());
                result.uptime = prefix
                    .split_once(" up ")
                    .map(|(_, v)| v.trim().trim_end_matches(',').trim().to_owned());
            }
            for line in services.lines().map(str::trim).filter(|s| !s.is_empty()) {
                let fields = line
                    .trim_start_matches(['*', '●', '×'])
                    .split_whitespace()
                    .collect::<Vec<_>>();
                if let [unit, _, "failed", ..] = fields.as_slice() {
                    result.failed.push(unit.to_string())
                } else {
                    result.partial = true
                }
            }
            // journalctl may fail before awk emits a misleading zero.
            if !partial
                || !clean
                    .lines()
                    .take_while(|s| *s != "系统运行")
                    .any(|s| s.to_ascii_lowercase().contains("journal"))
            {
                result.ssh = ssh.trim().parse().ok();
            }
            result.web = web(sample);
            result.partial |= result.ssh.is_none() || result.web.is_none();
        } else {
            let (avg, mem) = overview.strip_prefix("负载  ")?.split_once("\n内存\n")?;
            result.load = load(
                avg.split_once("load average:")
                    .map_or(avg, |(_, tail)| tail)
                    .trim(),
            );
            for line in mem.lines() {
                let cols = line.split_whitespace().collect::<Vec<_>>();
                if let ["Mem:", total, used, _, _, _, available, ..] = cols.as_slice() {
                    result.memory =
                        Some((used.to_string(), total.to_string(), available.to_string()));
                }
            }
            let (disks, procs) = fs.split_once("\n进程   CPU%  MEM%  名称\n")?;
            volumes = disks;
            for line in procs.lines().take(12) {
                let cols = line.split_whitespace().collect::<Vec<_>>();
                if let [pid, cpu, mem, name @ ..] = cols.as_slice() {
                    if pid.parse::<u32>().is_ok()
                        && !name.is_empty()
                        && [cpu, mem]
                            .iter()
                            .all(|v| v.parse::<f32>().is_ok_and(|n| n.is_finite() && n >= 0.))
                    {
                        result
                            .processes
                            .push((name.join(" "), cpu.to_string(), mem.to_string()));
                    }
                }
            }
            result.partial |= result.memory.is_none() || result.processes.is_empty();
        }
        for line in volumes
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.starts_with("Filesystem "))
        {
            if let Some(d) = disk(line) {
                result.disks.push(d);
            } else {
                result.partial = true
            }
        }
        result.partial |= result.load.is_none() || result.disks.is_empty();
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const REPORT:&str="系统运行\n 09:24:11 up 4 days, 18:14, 4 users, load average: 0.29, 0.13, 0.06\n\n失败的服务\n* aegis.service loaded failed failed Aegis Service\n\n最近 15 分钟 SSH 失败登录次数\n0\n\nWeb 请求抽样 · 最近 3000 条\n5xx 0 401/403 0 疑似异常参数 0\n\n文件系统\nFilesystem Size Used Avail Use% Mounted on\n/dev/vda3 40G 14G 25G 36% /\noverlay 40G 14G 25G 36% /a b";
    #[test]
    fn security_snapshot_keeps_zero_and_real_load() {
        let r = Inspection::parse(REPORT).unwrap();
        assert_eq!(r.failed, ["aegis.service"]);
        assert_eq!(r.ssh, Some(0));
        assert_eq!(r.web, Some([0; 3]));
        assert_eq!(r.load, Some([0.29, 0.13, 0.06]));
        assert_eq!(r.disks[1].mount, "/a b");
        assert!(!r.partial);
    }
    #[test]
    fn missing_stats_never_become_zero() {
        let r = Inspection::parse(&format!(
            "部分数据未采集\nerror\n{}",
            REPORT
                .replace("5xx 0 401/403 0 疑似异常参数 0", "无法读取 Nginx 日志")
                .replace("0.29", "NaN")
        ))
        .unwrap();
        assert!(r.partial && r.web.is_none() && r.load.is_none());
        assert!(Inspection::parse(&format!("[ALERT] {REPORT}")).is_none());
        assert!(Inspection::parse("已发布").is_none());
    }
    #[test]
    fn resource_snapshot() {
        let r=Inspection::parse("负载  0.1 0.2 0.3 1/2 50\n\n内存\nMem: 2Gi 1Gi 512Mi 0 512Mi 980Mi\n\n文件系统\n/dev/vda 10G 9G 1G 90% /\n\n进程   CPU%  MEM%  名称\n123 105.0 2.1 custom service").unwrap();
        assert_eq!(r.memory.unwrap().2, "980Mi");
        assert_eq!(r.processes[0].0, "custom service");
        assert_eq!(r.disks[0].percent, 90);
    }
}
