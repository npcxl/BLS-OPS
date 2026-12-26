//! Bounded local observations only. No SQL, account names, hostnames or parameters.
use super::{Point, Rules};
use crate::database::DbErrorInfo;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::net::IpAddr;

#[derive(Serialize, Deserialize)]
pub(super) struct Client {
    pub ip: String,
    pub count: u64,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Hot {
    id: String,
    calls: u64,
    rate: f64,
}

impl Point {
    pub(super) fn reason(&mut self, keys: &[&str], why: &str) {
        for key in keys {
            self.reasons
                .entry(key.to_string())
                .or_insert_with(|| why.to_owned());
        }
    }
    pub(super) fn problem(&mut self, keys: &[&str], e: &DbErrorInfo) {
        let reason = match (e.stage.as_str(), e.code, e.sql_state.as_deref()) {
            ("permission", _, _)
            | (_, Some(1044 | 1142 | 1143 | 1227), _)
            | (_, _, Some("42501")) => "denied",
            (_, Some(1054 | 1064 | 1109 | 1146 | 1193 | 1235), _)
            | (_, _, Some("42P01" | "42703" | "55000")) => "unsupported",
            _ => "readFailed",
        };
        self.reason(keys, reason);
    }
    pub(super) fn finish(&mut self, rules: &Rules) {
        self.values.retain(|key, _| rules.contains_key(key));
        self.reasons
            .retain(|key, _| rules.contains_key(key) && !self.values.contains_key(key));
        for key in rules.keys() {
            if !self.values.contains_key(key) {
                self.reason(&[key], "missing");
            }
        }
    }
    pub(super) fn sources(&mut self, rows: Vec<(String, u64)>, with_port: bool) {
        if rows.len() > 256 {
            self.reason(&["clientSessions"], "tooMany");
            return;
        }
        let mut total = 0;
        let mut clients = std::collections::BTreeMap::<IpAddr, u64>::new();
        for (host, n) in rows {
            total += n;
            let raw = if with_port {
                host.rsplit_once(':')
                    .filter(|(_, port)| port.parse::<u16>().is_ok())
                    .map_or(host.as_str(), |(ip, _)| ip)
            } else {
                host.as_str()
            };
            if let Ok(ip) = raw.trim_matches(['[', ']']).parse::<IpAddr>() {
                *clients.entry(ip).or_default() += n;
            } else {
                self.unresolved += n;
            }
        }
        self.clients = clients
            .into_iter()
            .map(|(ip, count)| Client {
                ip: ip.to_string(),
                count,
            })
            .collect();
        self.clients.sort_by_key(|c| std::cmp::Reverse(c.count));
        self.clients.truncate(8);
        self.values.insert("clientSessions".into(), total as f64);
    }
    pub(super) fn fingerprint(&mut self, key: &str, count: u64) {
        let id: String = Sha256::digest(key.as_bytes())[..12]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        self.counters.insert(id, count);
    }
    pub(super) fn compare(&mut self, prev: Option<&mut Self>, continuous: bool) {
        let Some(prev) = prev else { return };
        // Reused across polls only, never compute deltas across a reset,
        // an interrupted check, or a gap after sleep.
        let before = std::mem::take(&mut prev.counters);
        let elapsed = self.at - prev.at;
        if !continuous
            || !(1000..=105000).contains(&elapsed)
            || matches!((self.values.get("uptime"),prev.values.get("uptime")),(Some(a),Some(b)) if a<b)
        {
            return;
        }
        if let (Some(n), Some(old)) = (self.slow_counter, prev.slow_counter) {
            if n >= old {
                self.values.insert("newSlow".into(), n - old);
                self.reasons.remove("newSlow");
            }
        }
        if self.counters.is_empty() {
            return;
        }
        for (key, now) in &self.counters {
            let Some(delta) = before.get(key).and_then(|old| now.checked_sub(*old)) else {
                continue;
            };
            let rate = delta as f64 * 1000.0 / elapsed as f64;
            self.hot.push(Hot {
                id: key.chars().take(8).collect(),
                calls: delta,
                rate,
            });
        }
        self.hot.sort_by_key(|row| std::cmp::Reverse(row.calls));
        if let Some(first) = self.hot.first() {
            self.values.insert("repeatRate".into(), first.rate);
            self.reasons.remove("repeatRate");
        }
        self.hot.retain(|row| row.calls > 0);
        self.hot.truncate(3);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clients_are_grouped_without_usernames_ports_or_dns_names() {
        let mut p = Point::default();
        p.sources(
            vec![
                ("10.2.0.4:123".into(), 2),
                ("10.2.0.4:456".into(), 3),
                ("[2001:db8::1]:42".into(), 1),
                ("not-an-ip:42".into(), 2),
                ("localhost".into(), 1),
            ],
            true,
        );
        assert_eq!(p.clients.len(), 2);
        assert_eq!(p.clients[0].ip, "10.2.0.4");
        assert_eq!(p.clients[0].count, 5);
        assert_eq!(p.clients[1].ip, "2001:db8::1");
        assert_eq!(p.unresolved, 3);
        assert_eq!(p.values["clientSessions"], 9.);
        assert!(!serde_json::to_string(&p).unwrap().contains("not-an-ip"));
    }
    #[test]
    fn rate_needs_two_comparable_samples_and_never_stores_query_text() {
        let make = |at, n| {
            let mut p = Point {
                at,
                ..Default::default()
            };
            p.fingerprint("opaque server id", n);
            p
        };
        let mut previous = make(1000, 10);
        let mut current = make(61000, 1510);
        current.compare(Some(&mut previous), true);
        assert_eq!(current.values["repeatRate"], 25.);
        assert_eq!(current.hot[0].calls, 1500);
        assert!(previous.counters.is_empty());
        assert!(!serde_json::to_string(&current).unwrap().contains("opaque"));
        for (time, n, continuous) in [
            (121000, 3, true),
            (221000, 5000, true),
            (121000, 5000, false),
        ] {
            let mut next = make(time, n);
            next.compare(Some(&mut make(61000, 1510)), continuous);
            assert!(!next.values.contains_key("repeatRate"));
        }
    }
    #[test]
    fn slow_increments_do_not_bridge_missing_readings_resets_or_restarts() {
        for (counter, uptime, continuous, expected) in [
            (43., 200., true, Some(4.)),
            (39., 200., true, Some(0.)),
            (3., 200., true, None),
            (43., 2., true, None),
            (43., 200., false, None),
        ] {
            let p = |at, n, up| Point {
                at,
                slow_counter: Some(n),
                values: super::super::Values::from([("uptime".into(), up)]),
                ..Default::default()
            };
            let mut now = p(61000, counter, uptime);
            now.compare(Some(&mut p(1000, 39., 140.)), continuous);
            assert_eq!(now.values.get("newSlow").copied(), expected);
        }
    }
    #[test]
    fn legacy_points_and_denied_metrics_never_become_fake_zeroes() {
        let mut p: Point = serde_json::from_str(r#"{"at":1,"values":{"latency":4}}"#).unwrap();
        p.problem(&["admins"], &DbErrorInfo::new("permission", "private"));
        p.reason(&["broken", "lag"], "noChannels");
        p.finish(&Rules::from([
            ("admins".into(), None),
            ("lag".into(), None),
            ("latency".into(), None),
            ("size".into(), None),
        ]));
        assert_eq!(p.reasons["admins"], "denied");
        assert_eq!(p.reasons["lag"], "noChannels");
        assert_eq!(p.reasons["size"], "missing");
        assert!(!p.reasons.contains_key("broken"));
        assert_eq!(p.values.len(), 1);
    }
}
