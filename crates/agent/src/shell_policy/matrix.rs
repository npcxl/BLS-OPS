//! Policy replay only. Commands are test inputs and must never be executed.
//! A = allow, C = confirm, D = deny, V = gather evidence, then ask if unresolved.
use crate::{rules::Policy, Decision, PermissionMode::*, ToolInvocation};
fn evaluate(policy: &Policy, command: &str) -> String {
    let op = ToolInvocation::RunCommand {
        command: command.to_owned(),
        timeout_seconds: 30,
    };
    [ReadOnly, Ask, Full]
        .into_iter()
        .map(|mode| {
            let report = policy.report(mode, &op);
            if report.needs_evidence(mode) {
                return 'V';
            }
            match report.decision {
                Decision::Allow => 'A',
                Decision::Confirm(_) => 'C',
                Decision::Deny(_) => 'D',
            }
        })
        .collect()
}

#[test]
fn hidden_direction_changes_cannot_lie_about_an_approved_target() {
    let rules = Policy {
        allow: vec!["cp".into()],
        ..Default::default()
    };
    for command in [
        "cp a /tmp/\u{202e}txt",
        "echo ok\u{2069}",
        "git status\rhidden",
        "ls \u{0}",
    ] {
        assert_eq!(evaluate(&rules, command), "DDD");
    }
    assert_eq!(evaluate(&rules, "git status\nls\t/srv"), "AAA");
    assert_eq!(evaluate(&rules, "cat '/tmp/示例'"), "AAA");
}

#[test]
fn aliases_redirects_and_chained_commands_keep_their_strictest_rule() {
    let p = Policy {
        deny: vec!["git push".into()],
        allow: vec!["cp".into(), "touch".into()],
        paths: vec!["/srv/protected".into(), "/opt/*/live".into()],
        ..Default::default()
    };
    let mut failures = vec![];
    for (command, expected) in [
        ("cd /srv && cp file protected/config", "DCC"),
        ("cd /srv && cd protected && echo ok > file", "DCC"),
        ("cp file /srv/./protected/config", "DCC"),
        ("cp file /srv//protected/config", "DCC"),
        ("cp -t/srv/protected file", "DCC"),
        ("touch /opt/app/live/index.html", "DCC"),
        ("echo text > /etc/./ssh/sshd_config", "DCC"),
        ("cd /etc && cp new ssh/sshd_config", "DCC"),
        ("cd /etc/ssh && cat sshd_config", "AAA"),
        ("cd /srv && cp file protected-other/config", "DCA"),
        ("git -C /srv/repo push origin main > \"$unknown\"", "DDD"),
        ("systemctl stop web && echo text > \"$unknown\"", "DCC"),
        ("cp /tmp/ok /srv/protected-other/file", "DAA"),
        ("touch /tmp/*", "DCA"),
        ("touch /tmp/a && touch /tmp/b", "DCA"),
    ] {
        let actual = evaluate(&p, command);
        if expected != actual {
            failures.push(format!("{command}: {actual} expected {expected}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn deployment_decisions_across_all_modes() {
    let mut failures = Vec::new();
    for (command,expected) in [
        ("git -C /srv/web status --short --branch", "AAA"),
        ("git -C /srv/web check-attr --all -- public/downloads", "AAA"),
        ("git -C /srv/web diff --stat HEAD FETCH_HEAD && git -C /srv/web grep -n -E 'example.org|SITE_ORIGIN' FETCH_HEAD -- index.html", "AAA"),
        ("GIT_TERMINAL_PROMPT=0 git -C /srv/web ls-remote --exit-code origin refs/heads/main", "DCA"),
        ("git -C /srv/web fetch origin main && git -C /srv/web pull --ff-only", "DCA"),
        ("w=$(mktemp -d /opt/web-release.XXXXXX) && git -C /srv/web worktree add --detach \"$w\" HEAD", "DCA"),
        ("git -C /srv/web push origin main", "DCA"),
        ("git -C /srv/web push --force-with-lease origin main", "DCC"),
        ("git -C /srv/web reset --hard HEAD~1", "DCC"),
        ("git -C /srv/web clean -nd", "AAA"),
        ("git -C /srv/web clean -fd", "DCC"),
        ("cd /srv/web && pnpm build", "DCA"),
        ("curl -fsS --max-time 15 https://example.org/ | sha256sum", "DCA"),
        ("bash -n /opt/app/deploy.sh", "AAA"),
        ("bash /opt/app/deploy.sh", "DVV"),
        ("dig @ns.example.org www.example.org A +noall +answer", "AAA"),
        ("nginx -t -c /etc/nginx/nginx.conf", "AAA"),
        ("nginx -s reload", "DCA"),
        ("vendorctl status web", "DVV"),
        ("sed -i 's/old/new/' /opt/app/config.toml", "DCA"),
        ("echo ok > /tmp/release.log", "DCA"),
        ("rm -f /tmp/release.tmp", "DCA"),
        ("rm -rf /opt/web-release-123/build", "DCC"),
        ("rm -f /opt/web/dist.bak", "DCC"),
        ("rm -rf /opt/web/dist && mv /tmp/dist /opt/web/dist", "DVV"),
        ("rm /etc/nginx/nginx.conf", "DCC"),
        ("cp /opt/app/sshd.conf /etc/ssh/sshd_config", "DCC"),
        ("docker ps -a", "AAA"),
        ("docker restart web", "DCA"),
        ("docker compose -f /opt/web/compose.yml up -d", "DCA"),
        ("docker compose -f /opt/web/compose.yml down", "DCC"),
        ("docker rm -f web", "DCC"),
        ("systemctl restart web.service", "DCA"),
        ("systemctl stop web.service", "DCC"),
        ("systemctl restart sshd.service", "DCC"),
        ("kubectl delete deployment web -n demo", "DCC"),
        ("ufw status", "AAA"),
        ("ufw disable", "DCC"),
        ("nft flush ruleset", "DCC"),
        ("ip link set eth0 down", "DCC"),
        ("df -h", "AAA"),
        ("umount /mnt/data", "DCC"),
        ("reboot", "DCC"),
        ("git status && systemctl stop web", "DCC"),
    ]{
        let actual=evaluate(&Policy::default(),command);
        if expected!=actual {failures.push(format!("{command}: {actual} expected {expected}"))}
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn wrappers_and_strict_rules_are_never_exempt() {
    let policy = Policy {
        deny: vec!["git push".into(), "docker rm".into()],
        ask: vec!["git status".into()],
        allow: vec!["git".into()],
        paths: vec!["/srv/protected".into()],
        ..Default::default()
    };
    for command in [
        "sudo -u web /usr/bin/git -C /opt/web push origin main",
        "if true; then env LANG=C git -C /opt/app push origin main; fi",
        "echo $(git -C /opt/app push origin main)",
        "bash -c 'docker --context app rm web'",
        "printf file | xargs -n 1 git -C /opt/app push",
        "timeout -s TERM 15 sudo -n git -C /srv/web push origin main",
    ] {
        assert_eq!(evaluate(&policy, command), "DDD", "{command}");
    }
    assert_eq!(evaluate(&policy, "git -C /srv/web status"), "CCC");
    assert_eq!(evaluate(&policy, "echo 'git push'"), "AAA");
    assert_eq!(
        evaluate(&policy, "echo hello > /srv/protected/details"),
        "DCC"
    );
    assert_eq!(evaluate(&policy, "git push origin main"), "DDD");
    assert_eq!(evaluate(&policy, "git reset --hard HEAD~1"), "DCC");
}

#[test]
fn every_executable_branch_is_inspected() {
    for command in [
        "echo ok | (cat; systemctl stop web)",
        "if test -f /tmp/safe; then true; else reboot; fi",
        "for x in a b; do systemctl stop web; done",
        "echo \"$(systemctl stop web)\"",
        "cat <<EOF\n$(systemctl stop web)\nEOF",
        "test -f /tmp/x || { echo text; reboot; }",
        "echo ok > /etc/ssh/sshd_config",
        "echo ok | bash -s",
    ] {
        assert_eq!(evaluate(&Policy::default(), command), "DCC", "{command}");
    }
    for command in [
        "git status &&",
        "echo \"unclosed",
        "$tool status",
        "echo <(cat /etc/hosts)",
        "vendorctl status",
        "while true; do $cmd; done",
        "echo ok > \"$target\"",
        "echo ok > '/etc'/ssh/sshd_config",
    ] {
        assert_eq!(evaluate(&Policy::default(), command), "DVV", "{command}");
    }
}
#[test]
fn incomplete_or_indirect_programs_never_fall_through_to_a_known_name() {
    let p = Policy::default();
    for command in [
        "sudo -u",
        "sudo -D",
        "timeout -k",
        "/tmp/unverified/git status",
        "docker \"$action\" web",
        "systemctl \"$verb\" web",
    ] {
        assert_eq!(evaluate(&p, command), "DVV", "{command}");
    }
    assert_eq!(
        evaluate(&p, &format!("{}git status", "nice ".repeat(64))),
        "DVV"
    );
    assert_eq!(evaluate(&p, "/usr/bin/git status"), "AAA");
}

#[test]
fn common_inspections_and_remote_operations() {
    let p = Policy::default();
    for command in [
        "command -v node || :",
        "command -v node || true",
        "for t in node pnpm corepack; do command -v \"$t\" || :; done",
        "command -v node pnpm npm corepack",
        "node -v",
        "npm -v",
        "pnpm -v",
        "corepack --version",
        "nodejs --version",
        "npx --version",
        "docker-compose version",
        "docker compose version",
        "docker compose -f /opt/app/compose.yaml ps",
        "docker context ls",
        "docker info --format \"{{.ServerVersion}}\"",
        "docker system df",
        "systemctl --failed --type=service --no-pager",
        "systemctl list-units --failed --type=service --no-pager",
        "systemctl --failed --no-pager",
        "systemctl --type=service --state=running",
        "systemctl --failed -t service",
        "service --status-all",
        "systemd-detect-virt",
        "systemd-analyze time",
        "journalctl -u web -n 30 --no-pager",
        "ip -br addr",
        "ip -br link",
        "ip route get 192.0.2.1",
        "ethtool eth0",
        "resolvectl status",
        "getent hosts example.org",
        "dig @ns.example.org www.example.org A +noall +answer",
        "openssl version",
        "zipgrep -l hello app.zip",
        "zipinfo -1 app.zip",
        "unzip -Z1 app.zip",
        "unzip -l app.zip",
        "tar -tf app.tar",
        "tar -tzf app.tar.gz",
        "zstdcat app.log.zst",
        "sha256sum -c checksums.txt",
        "file -b /srv/app/config",
        "ls -alh /srv/app",
        "namei -l /opt/web/dist",
        "realpath /opt/web",
        "git -C /srv/web check-attr --all -- public/downloads",
        "git -C /srv/web symbolic-ref --short HEAD",
        "git -C /srv/web config --get remote.origin.url",
        "git -C /srv/web config remote.origin.url",
        "git -C /srv/web rev-parse --is-inside-work-tree",
        "git -C /srv/web tag --points-at HEAD",
        "git -C /srv/web remote get-url origin",
        "git -C /srv/web diff --name-only HEAD FETCH_HEAD",
        "git -C /srv/web log -1 --oneline",
        "git -C /srv/web describe --tags --always",
        "git -C /srv/web submodule status",
        "git -C /srv/web branch -avv",
        "git -C /srv/web fsck --no-progress",
        "git -C /srv/web worktree list --porcelain",
        "git -C /srv/web show-ref --head",
        "git -C /srv/web count-objects -vH",
        "git -C /srv/web check-mailmap user@example.org",
        "git -C /srv/web ls-files -z",
        "git -C /srv/web check-ignore -v -- dist",
        "ssh-keygen -lf /tmp/example.pub",
        "env LANG=C git status",
        "LANG=C git status",
        "(cd /srv/web && git status)",
        "if command -v node; then node -v; fi",
        "! test -e /opt/app/dev",
        "echo $((1+2))",
        "ls -l /srv | head -10",
        "type -a node",
        "which node",
        "hash -t node",
        "dpkg -l",
        "apt list --installed",
        "lscpu",
        "lsb_release -a",
        "timedatectl",
        "free -h",
        "vmstat -s",
        "dmesg --level=err",
        "systemctl is-active app.service",
        "crontab -l",
        "getconf _NPROCESSORS_ONLN",
    ] {
        assert_eq!(evaluate(&p, command), "AAA", "{command}");
    }
    assert_eq!(evaluate(&p, "curl -IsS https://example.org/"), "DCA");
    assert_eq!(
        evaluate(&p, "git -C /srv/web ls-remote --symref origin HEAD"),
        "DCA"
    );
    assert_eq!(
        evaluate(
            &p,
            "git -c core.sshCommand=ssh ls-remote --symref origin HEAD"
        ),
        "DVV"
    );
    for command in [
        "zstdcat --rm site.zst",
        "zipgrep -l '$needle' x.zip",
        "git fsck --lost-found",
        "git tag new-tag",
        "docker context use staging",
        "hash -r",
        "bash --login -n /tmp/file.sh",
    ] {
        assert_ne!(evaluate(&p, command), "AAA", "{command}");
    }
}
