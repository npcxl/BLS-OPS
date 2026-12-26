use super::*;

fn sample(n: usize) -> String {
    format!("--bls-monitor:system\nLinux 6.1 x86_64\n--bls-monitor:host\ndemo.invalid\n\
        --bls-monitor:time\n{} 0\n--bls-monitor:cpu\ncpu  {} 0 0 {} 0 0 0 0\ncpu0 1\ncpu1 1\n\
        --bls-monitor:net\neth0: {} 0 0 0 0 0 0 0 {} 0 0 0 0 0 0 0\n\
        --bls-monitor:memory\nMemTotal: 8388608 kB\nMemAvailable: 3145728 kB\n\
        --bls-monitor:load\n0.38 0.26 0.31 1/200 123\n\
        --bls-monitor:disk\n/dev/vda1 ext4 107374182400 42949672960 64424509440 40% /\n/dev/vdb1 ext4 214748364800 193273528320 21474836480 90% /data\n\
        --bls-monitor:process\n107 www 13.1 6.0 S Sat Dec 26 12:55:00 2026 edge-proxy\n209 demo 2.1 10.1 S Sat Dec 26 12:57:00 2026 worker\n--bls-monitor:end\n",
        120000+5*n, 150+25*n,450+75*n, 2000000+5000*n,600000+2000*n)
}

#[test]
fn reads_deltas_and_disks_without_inventing_a_first_rate() {
    let first = readout::parse_output(&sample(0), None, false).unwrap();
    assert!(first.cpu.is_none() && first.throughput().is_none());
    let current = readout::parse_output(&sample(1), Some(&first.counters), false).unwrap();
    assert!(!current.incomplete);
    assert_eq!(current.cores, 2);
    assert_eq!(current.cpu, Some(25.));
    assert_eq!(current.throughput(), Some((1000., 400.)));
    assert_eq!(current.primary_disk().unwrap().mount_point, "/");
    assert_eq!(current.processes.len(), 2);
    assert_eq!(current.memory.unwrap().usage_percent, 62.5);
    let warmup=sample(1).replace("--bls-monitor:time","--bls-monitor:base-time\n120000\n--bls-monitor:base-cpu\ncpu 150 0 0 450 0 0 0 0\n--bls-monitor:time");
    assert_eq!(
        readout::parse_output(&warmup, None, false).unwrap().cpu,
        Some(25.)
    );
}

#[test]
fn handles_partials_counter_resets_and_non_linux_hosts() {
    assert!(matches!(
        readout::parse_output("", None, false),
        Err(Error::Invalid)
    ));
    assert!(matches!(
        readout::parse_output("--bls-monitor:system\nDarwin 24 arm64", None, false),
        Err(Error::Unsupported(_))
    ));
    let baseline = readout::parse_output(&sample(2), None, false).unwrap();
    let current = readout::parse_output(&sample(1), Some(&baseline.counters), true).unwrap();
    assert!(current.incomplete && current.cpu.is_none() && current.throughput().is_none());
    let missing = sample(2).replace("MemAvailable:", "Missing:");
    let r = readout::parse_output(&missing, None, false).unwrap();
    assert!(r.incomplete && r.memory.is_none());
    assert!(readout::command(true).contains("base-cpu"));
    assert!(!readout::command(false).contains("base-cpu"));
}

#[test]
fn paused_refresh_stale_response_and_last_good_sample() {
    let mut m = Monitor {
        paused: true,
        ..Default::default()
    };
    assert!(!m.due(false) && m.due(true));
    for n in 0..=HISTORY {
        let req = Uuid::new_v4();
        m.pending = Some(req);
        assert!(!m.due(true));
        m.finish(req, readout::parse_output(&sample(n), None, false), false);
        m.history.back_mut().unwrap().at -= chrono::Duration::seconds((HISTORY + 1 - n) as i64);
    }
    let req = Uuid::new_v4();
    m.pending = Some(req);
    m.finish(Uuid::new_v4(), Err(Error::Invalid), false);
    assert_eq!(m.pending, Some(req));
    assert!(m.error.is_none());
    m.finish(req, Err(Error::Invalid), false);
    assert!(m.latest.is_some() && m.reset_baseline());
    assert_eq!(m.history.len(), HISTORY);
    m.pending = Some(req);
    m.finish(req, readout::parse_output(&sample(0), None, false), true);
    assert_eq!(m.history.len(), 1);
    assert!(m.error.is_none());
}
