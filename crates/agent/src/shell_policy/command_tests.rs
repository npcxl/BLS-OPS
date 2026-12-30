//! Classification only: no spawned commands, credentials or SSH connections.
use super::{classify_command, CommandRisk};

#[test]
fn inspection_options_and_operands_are_distinguished() {
    for command in [
        "systemctl --failed --type=service --no-pager --no-legend",
        "systemctl -t service --state failed --plain",
        "service --status-all",
        "service worker status",
        "namei -l /etc/example.conf",
        "systemd-detect-virt --vm",
        "ssh-keygen -lf /home/app/.ssh/id_ed25519.pub",
        "ssh-keygen -E sha256 -lvf /tmp/key.pub",
        "ssh-keygen -l -f /tmp/key.pub",
        "ssh-keygen -F example.org -f /tmp/known_hosts",
        "nodejs --version",
        "npx -v",
        "corepack --version",
        "docker-compose --version",
        "docker-compose -f compose.yml ps",
        "docker compose -p app config --services",
        "git -C /srv/site config user.name",
        "git config --local --get remote.origin.url",
        "git config --file /tmp/config get --all fetch.prune",
        "git config --get-regexp '^remote\\.'",
        "git clean -nd",
        "git clean -fdxn -- build",
        "git clean --dry-run -d",
        "git branch -avv",
        "git branch -rvv",
        "git branch --list stable",
        "git remote -v",
        "tar -tzvf site.tar.gz",
        "tar tf app.tar",
        "tar --list --file=release.tar.xz",
        "tar -tvJf archive.tar.xz",
        "unzip -Z1 site.zip",
        "unzip -tq site.zip",
        "unzip -p site.zip manifest",
        "zipinfo -1 site.zip",
        "gzip -l sample.gz",
        "gzip -dc sample.gz",
        "xz -t sample.xz",
        "7z l -slt archive.7z",
        "ip -br addr",
        "ip route get 10.0.0.1",
        "ip -o -4 addr show dev eth0",
        "iptables -t filter -nvL INPUT --line-numbers",
        "ip6tables -S",
        "nft -a list ruleset",
        "ufw status verbose",
        "firewall-cmd --zone=public --list-all",
        "nmcli -t -f NAME,DEVICE connection show --active",
        "nmcli device status",
        "ifconfig eth0",
        "ethtool -i eth0",
        "resolvectl dns eth0",
        "kubectl -n app get pods",
        "kubectl get deployment delete",
        "docker logs stop",
        "systemctl status NetworkManager",
    ] {
        assert_eq!(
            classify_command(command),
            CommandRisk::ReadOnly,
            "{command}"
        );
    }
}

#[test]
fn changing_options_do_not_inherit_query_permissions() {
    for command in [
        "service --status-all restart",
        "systemctl --failed --type service restart web",
        "git config user.name alice",
        "git config --global --unset user.name",
        "git config --file --get user.name alice",
        "git clean -fd -- -n",
        "git clean -e -n -f",
        "git clean -n --no-dry-run -f",
        "git branch -avv -D main",
        "git remote -v remove origin",
        "nodejs version",
        "node version",
        "npx --version run",
        "corepack enable",
        "docker-compose -f deploy.yaml up -d",
        "docker compose config --output /tmp/rendered",
        "ssh-keygen -lf /tmp/key.pub -R example.org",
        "ssh-keygen -p -f /tmp/key",
        "tar -xzf site.tar.gz",
        "tar -cf site.tar -t",
        "tar -f -t -x",
        "tar -tf a.tar --checkpoint-action=exec=other",
        "unzip -d /tmp/site archive.zip",
        "xz -dk sample.xz",
        "gzip -t --rm site.gz",
        "7z x archive.7z",
        "TAR_OPTIONS=--remove-files tar -tf site.tar",
        "NODE_OPTIONS=-r node -v",
        "GIT_CONFIG_COUNT=1 git status",
        "LD_PRELOAD=/tmp/lib ls",
    ] {
        assert_ne!(
            classify_command(command),
            CommandRisk::ReadOnly,
            "{command}"
        );
    }
}

#[test]
fn cli_changes_that_can_disconnect_or_stop_workers_are_severe() {
    for command in [
        "ip link set dev eth0 down",
        "ip l s eth0 down",
        "ip addr flush dev eth0",
        "ip route replace default dev eth1",
        "ip -batch /tmp/routes",
        "route del default",
        "arp -d 10.0.0.1",
        "networkctl down eth0",
        "ifconfig eth0 down",
        "ifdown eth0",
        "ethtool -s eth0 speed 10",
        "nmcli -t networking off",
        "nmcli device disconnect eth0",
        "resolvectl dns eth0 10.1.1.1",
        "netplan apply",
        "sysctl -w net.ipv4.ip_forward=0",
        "iptables -F",
        "iptables -L -Z",
        "iptables-restore /tmp/rules",
        "ip6tables -P INPUT DROP",
        "nft flush ruleset",
        "nft -f /tmp/rules",
        "nft 'list ruleset; flush ruleset'",
        "ufw reset",
        "firewall-cmd --reload",
        "systemctl restart NetworkManager",
        "systemctl start poweroff.target",
        "service network restart",
        "ss -K dst 127.0.0.1",
        "docker rm -f api",
        "docker container rm --force api",
        "docker --context container container rm -vf api",
        "docker compose -f compose.yml rm --stop worker",
        "docker service rm proxy",
        "docker network disconnect test worker",
        "podman rm --force=true proxy",
        "kubectl delete pods --all",
        "kubectl --as get delete deployment api",
        "kubectl -n web delete service/web",
        "kubectl scale deployment/site --replicas=0",
        "kubectl drain worker",
        "helm -n web uninstall api",
    ] {
        assert!(
            matches!(
                classify_command(command),
                CommandRisk::Write { severe: true, .. }
            ),
            "{command}"
        );
    }
}

#[test]
fn inspection_programs_keep_pure_query_forms() {
    for command in [
        "mount -t ext4,xfs",
        "mount -l",
        "kill -0 123",
        "kill -l",
        "hostnamectl hostname",
        "loginctl -p State show-session 42",
        "pm2 logs web --nostream",
        "supervisorctl -c /opt/app/process.ini status",
        "redis-cli -n 2 get shutdown",
        "redis-cli --tls --sni cache.example info",
        "tree -L 2 /srv/site",
        "fd -t f index.html /srv/site",
        "xxd -g 1 -l 20 /tmp/header",
        "ss -tulpn",
        "nvidia-smi --query-gpu=name --format=csv",
        "sar -u 1 1",
        "openssl x509 -in /tmp/server.pem -noout -dates",
        "sort -nr -- /tmp/list",
        "sed -n '/error/p' /tmp/log",
        "awk '{print $1}' /tmp/log",
        "find /tmp -type f -print",
        "grep -F -- --exec /tmp/log",
        "fd -- --exec",
        "dmesg -T",
        "journalctl -u web -n 20",
    ] {
        assert_eq!(
            classify_command(command),
            CommandRisk::ReadOnly,
            "{command}"
        );
    }
}

#[test]
fn inspection_options_that_write_or_invoke_programs_need_review() {
    for command in [
        "tree -o /tmp/tree /srv",
        "sort -rno/tmp/result /tmp/list",
        "xxd -r -p /tmp/in /tmp/out",
        "xxd /tmp/in /tmp/out",
        "dmesg --read-clear",
        "dmesg -c",
        "lastlog --clear -u app",
        "sensors -s",
        "hostnamectl hostname renamed",
        "systemd-analyze log-level debug",
        "ss -D /tmp/sockets",
        "sar -o /tmp/report",
        "dmidecode --dump-bin /tmp/report",
        "nvidia-smi --filename=/tmp/state",
        "openssl s_client -keylogfile /tmp/report",
        "openssl x509 -out /tmp/target",
        "redis-cli --rdb info",
        "redis-cli --pipe get",
        "yq --split-exp .key /tmp/test",
    ] {
        assert_ne!(
            classify_command(command),
            CommandRisk::ReadOnly,
            "{command}"
        );
    }
    for command in [
        "fd --exec helper",
        "fd -X helper",
        "rg --hostname-bin=helper search",
        "sort --compress-program=helper",
        "awk 'BEGIN { system    (\"helper\") }'",
        "awk -f/tmp/job",
        "sed -f /tmp/program",
        "rpm -qa --pipe helper",
        "openssl x509 -engine external",
    ] {
        assert!(
            matches!(
                classify_command(command),
                CommandRisk::Unknown { .. } | CommandRisk::Write { severe: true, .. }
            ),
            "{command}"
        );
    }
}

#[test]
fn destructive_service_flags_and_nested_actions_are_severe() {
    for command in [
        "mount -a",
        "mount --all",
        "mount --bind /srv/a /srv/b",
        "supervisorctl -c /tmp/config stop all",
        "pm2 --name status delete web",
        "nginx -squit",
        "apachectl -k graceful-stop",
        "loginctl terminate-session 7",
        "fuser -km /srv/site",
        "kill -9 -0",
        "pkill -9 web",
        "redis-cli -h cache SHUTDOWN",
        "redis-cli -n 0 FLUSHALL",
        "find /tmp -type f -delete",
        "find /tmp -exec systemctl stop web {} +",
        "find /tmp -exec echo {} + -exec systemctl stop web {} +",
        "find /tmp -fprint /etc/ssh/sshd_config",
        "sort -o/etc/ssh/sshd_config /tmp/sample",
    ] {
        assert!(
            matches!(
                classify_command(command),
                CommandRisk::Write { severe: true, .. }
            ),
            "{command}"
        );
    }
}
