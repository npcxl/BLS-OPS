use std::time::Duration;

use tokio::sync::watch;

use super::{
    evaluate_host_key, parse_ssh_target, ConnectOutcome, ConnectTarget, CredentialSecrets,
    Endpoint, HostKeyInfo, HostKeyVerdict,
};

fn key(fingerprint: &str) -> HostKeyInfo {
    HostKeyInfo {
        fingerprint: fingerprint.to_owned(),
        key_type: "ssh-ed25519".to_owned(),
    }
}

fn target(host: &str, port: u16, known: Option<&str>) -> ConnectTarget {
    ConnectTarget {
        host: host.to_owned(),
        port,
        username: "root".to_owned(),
        secrets: CredentialSecrets {
            credential_type: "password".to_owned(),
            secret: "pw".to_owned(),
            passphrase: None,
        },
        known_fingerprint: known.map(str::to_owned),
        proxy_jump: None,
    }
}

#[test]
fn parses_user_host_port_and_rejects_invalid() {
    let (user, host, port) = parse_ssh_target("root@10.0.0.11:2222", 22).unwrap();
    assert_eq!(
        (user.as_str(), host.as_str(), port),
        ("root", "10.0.0.11", 2222)
    );
    let (user, host, port) = parse_ssh_target("root@[2001:db8::1]:2200", 22).unwrap();
    assert_eq!(
        (user.as_str(), host.as_str(), port),
        ("root", "2001:db8::1", 2200)
    );
    let (_, host, port) = parse_ssh_target("deploy@example.com", 22).unwrap();
    assert_eq!((host.as_str(), port), ("example.com", 22));
    assert!(parse_ssh_target("10.0.0.11", 22).is_err());
    assert!(parse_ssh_target("   ", 22).is_err());
    assert!(parse_ssh_target("root@host:99999", 22).is_err());
}

#[test]
fn host_key_trust_matrix_names_the_failing_hop() {
    let endpoint = Endpoint {
        host: "a",
        port: 22,
    };
    assert_eq!(
        evaluate_host_key(endpoint, None, &key("SHA256:new")),
        HostKeyVerdict::Unknown {
            challenge_host: "a".to_owned(),
            challenge_port: 22,
        }
    );
    assert_eq!(
        evaluate_host_key(endpoint, Some("SHA256:same"), &key("SHA256:same")),
        HostKeyVerdict::Trusted
    );
    assert_eq!(
        evaluate_host_key(endpoint, Some("SHA256:old"), &key("SHA256:new")),
        HostKeyVerdict::Changed {
            challenge_host: "a".to_owned(),
            challenge_port: 22,
            known_fingerprint: "SHA256:old".to_owned(),
        }
    );

    let jump = target("jump.internal", 2022, None);
    let mut dest = target("db.internal", 22, None);
    dest.proxy_jump = Some(Box::new(jump));
    let jump_hop = dest.proxy_jump.as_ref().expect("jump hop");
    match evaluate_host_key(jump_hop.endpoint(), None, &key("SHA256:jump")) {
        HostKeyVerdict::Unknown {
            challenge_host,
            challenge_port,
        } => {
            assert_eq!(challenge_host, "jump.internal");
            assert_eq!(challenge_port, 2022);
        }
        other => panic!("unexpected verdict: {other:?}"),
    }
    let outcome = ConnectOutcome::HostKeyChanged {
        host_key: key("SHA256:new"),
        known_fingerprint: "SHA256:old".to_owned(),
        challenge_host: "jump.internal".to_owned(),
        challenge_port: 2022,
    };
    assert_eq!(
        outcome.challenge_label().as_deref(),
        Some("jump.internal:2022")
    );
}

#[test]
fn decoder_handles_utf8_split_and_gb18030_fallback() {
    use super::{OutputDecoder, SessionEncoding};
    let bytes = "中文".as_bytes();
    let mut decoder = OutputDecoder::new(SessionEncoding::Utf8);
    assert_eq!(decoder.feed(&bytes[..1]), "");
    assert_eq!(decoder.feed(&bytes[1..]), "中文");

    let mut decoder = OutputDecoder::new(SessionEncoding::Auto);
    assert_eq!(decoder.feed("hello\n".as_bytes()), "hello\n");
    assert_eq!(decoder.feed(&[0xC4]), "");
    assert_eq!(decoder.feed(&[0xE3, 0xBA, 0xC3]), "你好");
}

#[test]
fn stream_decoder_preserves_chinese_across_every_split() {
    use super::Utf8StreamDecoder;
    let text = "磁盘使用率 85% 中文测试";
    let bytes = text.as_bytes();
    for cut in 1..bytes.len() {
        let mut decoder = Utf8StreamDecoder::new();
        let mut out = String::new();
        out.push_str(&decoder.feed(&bytes[..cut]));
        out.push_str(&decoder.feed(&bytes[cut..]));
        out.push_str(&decoder.flush());
        assert_eq!(out, text);
    }
}

#[tokio::test]
async fn command_timeout_cancels_without_waiting_for_completion() {
    use super::session::timed;
    let (_sender, mut receiver) = watch::channel(false);
    let started = tokio::time::Instant::now();
    let result: anyhow::Result<()> = timed(
        async {
            tokio::time::sleep(Duration::from_secs(30)).await;
        },
        started + Duration::from_millis(30),
        &mut receiver,
        Duration::from_secs(5),
    )
    .await;
    assert!(result
        .expect_err("must time out")
        .to_string()
        .contains("超时"));
    assert!(started.elapsed() < Duration::from_secs(2));
}
