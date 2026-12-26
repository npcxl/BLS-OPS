//! One fixed read-only request per sample. The first request also obtains a
//! baseline, so the first CPU and network rates don't start at a fictitious 0.
use super::{model::*, parse};
use std::{collections::HashMap, time::Duration};

const TAG: &str = "--bls-monitor:";

pub(super) fn command(warmup: bool) -> String {
    // Only constants from the shared Linux command table go into this command.
    let mut cmd = String::from("export LC_ALL=C\n");
    let mut section = |label: &str, command: &str| {
        cmd.push_str(&format!("printf '\\n{TAG}{label}\\n'\n{command}\n"));
    };
    section("system", CMD_UNAME);
    section("host", CMD_HOSTNAME);
    if warmup {
        section("base-time", CMD_UPTIME);
        section("base-cpu", "head -n 1 /proc/stat");
        section("base-net", "cat /proc/net/dev; sleep 0.25");
    }
    section("time", CMD_UPTIME);
    section("cpu", "grep '^cpu' /proc/stat");
    section("net", CMD_NETWORK);
    section("memory", CMD_MEMORY);
    section("load", CMD_LOADAVG);
    section("disk", &format!("{CMD_DISKS} | head -n 257"));
    // Only the executable name, never process arguments or the environment.
    section(
        "process",
        &format!("{CMD_PROCESSES} --sort=-pcpu | head -n 101"),
    );
    section(
        "gpu",
        &format!("if {CMD_PROBE_GPU} >/dev/null 2>&1; then {CMD_GPU}; fi"),
    );
    section("end", ":");
    cmd
}

#[derive(Clone)]
pub(super) struct Counters {
    pub uptime: f64,
    cpu: Option<CpuSample>,
    net: HashMap<String, NetSample>,
}

pub(super) struct Reading {
    pub host: String,
    pub kernel: String,
    pub counters: Counters,
    pub cores: u32,
    pub cpu: Option<f64>,
    pub load: Option<(f64, f64, f64)>,
    pub memory: Option<MemoryMetrics>,
    pub disks: Vec<DiskMetrics>,
    pub processes: Vec<ProcessInfo>,
    pub network: Vec<Interface>,
    pub gpus: Vec<GpuMetrics>,
    pub incomplete: bool,
}

pub(super) struct Interface {
    pub name: String,
    pub bytes: NetSample,
    pub speed: Option<(f64, f64)>,
}

impl Reading {
    pub fn throughput(&self) -> Option<(f64, f64)> {
        self.network
            .iter()
            .filter_map(|n| n.speed)
            .reduce(|(rx, tx), (down, up)| (rx + down, tx + up))
    }

    pub fn primary_disk(&self) -> Option<&DiskMetrics> {
        self.disks
            .iter()
            .find(|d| d.mount_point == "/")
            .or_else(|| self.disks.iter().max_by_key(|d| d.total))
    }
}

#[derive(Debug)]
pub(super) enum Error {
    Unsupported(String),
    Invalid,
    Ssh(String),
}

fn uptime(input: &str) -> Option<f64> {
    input
        .split_whitespace()
        .next()?
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v >= 0.)
}

pub(super) fn parse_output(
    output: &str,
    baseline: Option<&Counters>,
    partial: bool,
) -> Result<Reading, Error> {
    let sections: HashMap<_, _> = output
        .split(TAG)
        .skip(1)
        .filter_map(|s| s.split_once('\n'))
        .map(|(k, v)| (k.trim(), v.trim()))
        .collect();
    let get = |key: &str| sections.get(key).copied().unwrap_or("");
    let (os, kernel, arch) = parse::parse_uname(get("system"));
    if !os.is_empty() && os != SUPPORTED_OS {
        return Err(Error::Unsupported(os.chars().take(32).collect()));
    }
    let now = uptime(get("time")).ok_or(Error::Invalid)?;
    let cpu = parse::parse_cpu_stat(get("cpu"));
    let net = parse::parse_net_dev(get("net"));
    let memory = parse::parse_meminfo(get("memory")).filter(|m| {
        m.total > 0
            && (get("memory").contains("MemAvailable:") || get("memory").contains("MemFree:"))
    });
    let load = parse::parse_loadavg(get("load"))
        .filter(|(a, b, c)| [a, b, c].iter().all(|v| v.is_finite() && **v >= 0.));
    let mut disks = parse::parse_disk_usage(get("disk"));
    disks.retain(|disk| disk.usage_percent.is_finite());
    disks.sort_by(|a, b| {
        (b.mount_point == "/")
            .cmp(&(a.mount_point == "/"))
            .then_with(|| b.usage_percent.total_cmp(&a.usage_percent))
    });
    let mut processes = parse::parse_processes(get("process"), PROCESS_LIMIT);
    processes.retain(|proc| proc.cpu_percent.is_finite() && proc.memory_percent.is_finite());
    if cpu.is_none() && memory.is_none() && disks.is_empty() && net.is_empty() {
        return Err(Error::Invalid);
    }

    let first = uptime(get("base-time")).map(|uptime| Counters {
        uptime,
        cpu: parse::parse_cpu_stat(get("base-cpu")),
        net: parse::parse_net_dev(get("base-net")).into_iter().collect(),
    });
    let previous = first.as_ref().or(baseline).filter(|last| now > last.uptime);
    let usage = previous
        .and_then(|last| last.cpu)
        .zip(cpu)
        .filter(|(last, c)| {
            c.total > last.total
                && c.idle >= last.idle
                && c.idle - last.idle <= c.total - last.total
        })
        .map(|(last, c)| parse::cpu_usage_percent(&last, &c));
    let network = net
        .iter()
        .map(|(name, bytes)| {
            let speed = previous.and_then(|last| {
                let old = last.net.get(name)?;
                let elapsed = now - last.uptime;
                let rx = bytes.received.checked_sub(old.received)? as f64 / elapsed;
                let tx = bytes.transmitted.checked_sub(old.transmitted)? as f64 / elapsed;
                (rx.is_finite() && tx.is_finite()).then_some((rx, tx))
            });
            Interface {
                name: name.clone(),
                bytes: *bytes,
                speed,
            }
        })
        .collect();
    let incomplete = partial
        || !sections.contains_key("end")
        || cpu.is_none()
        || memory.is_none()
        || load.is_none()
        || disks.is_empty()
        || processes.is_empty()
        || get("net").is_empty()
        || get("disk").lines().count() >= 257;
    Ok(Reading {
        host: get("host").chars().take(128).collect(),
        kernel: format!("{os} {kernel} {arch}"),
        cores: cpu.map_or(0, |v| v.logical_cores),
        counters: Counters {
            uptime: now,
            cpu,
            net: net.into_iter().collect(),
        },
        cpu: usage,
        memory,
        load,
        disks,
        network,
        processes,
        gpus: parse::parse_nvidia_smi(get("gpu")),
        incomplete,
    })
}

pub(super) async fn collect(
    service: crate::server_service::ServerService,
    id: rust_ops_common::ids::ServerId,
    baseline: Option<Counters>,
) -> Result<Reading, Error> {
    let cmd = command(baseline.is_none());
    let result = service
        .exec(id, &cmd, Duration::from_secs(15))
        .await
        .map_err(|e| {
            Error::Ssh(
                rust_ops_common::redact::redact_str(&e.to_string())
                    .chars()
                    .take(200)
                    .collect(),
            )
        })?;
    let partial =
        result.truncated || result.exit_code != Some(0) || !result.stderr.trim().is_empty();
    parse_output(&result.stdout, baseline.as_ref(), partial)
}
