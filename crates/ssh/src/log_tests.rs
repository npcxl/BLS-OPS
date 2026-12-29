//! In-memory SSH peer. No listening port, local shell or external server.
use super::*;
use crate::{handshake::ClientHandler, SessionEncoding};
use russh::{
    client,
    keys::{ssh_key::private::Ed25519Keypair, HashAlg, PrivateKey},
    server, Channel, ChannelId,
};
use std::sync::atomic::AtomicBool;
use tokio::sync::{watch, Mutex};

struct Peer(mpsc::UnboundedSender<ChannelId>);

impl server::Handler for Peer {
    type Error = russh::Error;
    async fn auth_none(&mut self, _: &str) -> Result<server::Auth, Self::Error> {
        Ok(server::Auth::Accept)
    }
    async fn channel_open_session(
        &mut self,
        _: Channel<server::Msg>,
        reply: server::ChannelOpenHandle,
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    async fn exec_request(
        &mut self,
        id: ChannelId,
        data: &[u8],
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        match std::str::from_utf8(data).unwrap() {
            UNITS => {
                session.channel_success(id)?;
                session.data(id, "example.service loaded active running Example\n")?;
                session.exit_status_request(id, 0)?;
            }
            CONTAINERS => {
                session.channel_success(id)?;
                session.exit_status_request(id, 127)?;
            }
            "exec journalctl -u 'example.service' -n 200 -f --no-pager 2>&1" => {
                session.channel_success(id)?;
                session.data(id, "日志\n")?;
                return Ok(());
            }
            cmd if cmd.starts_with("nginx -t -q -c '/projects/.rust-ops-")
                && cmd.ends_with(".part'") =>
            {
                session.channel_success(id)?;
                session.exit_status_request(id, 0)?;
            }
            cmd if cmd.starts_with("nginx -t -q -c '/invalid/.rust-ops-")
                && cmd.ends_with(".part'") =>
            {
                session.channel_success(id)?;
                session.exit_status_request(id, 1)?;
            }
            _ => session.channel_failure(id)?,
        }
        session.eof(id)?;
        session.close(id)
    }

    async fn signal(
        &mut self,
        channel: ChannelId,
        signal: Sig,
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        if matches!(signal, Sig::TERM) {
            let _ = self.0.send(channel);
        }
        Ok(())
    }
}

pub(crate) async fn fixture() -> Result<(Arc<SshSession>, mpsc::UnboundedReceiver<ChannelId>)> {
    let (local, peer) = tokio::io::duplex(65536);
    let key = PrivateKey::from(Ed25519Keypair::from_seed(&[3; 32]));
    let expected = key.public_key().fingerprint(HashAlg::Sha256).to_string();
    let config = server::Config {
        keys: vec![key],
        ..Default::default()
    };
    let (tx, rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        server::run_stream(Arc::new(config), peer, Peer(tx))
            .await
            .unwrap()
            .await
    });
    let dead = Arc::new(AtomicBool::new(false));
    let handler = ClientHandler {
        expected: Some(expected),
        observed: Arc::default(),
        dead: dead.clone(),
    };
    let mut handle = client::connect_stream(Arc::default(), local, handler).await?;
    assert!(handle.authenticate_none("fixture").await?.success());
    let session = SshSession {
        endpoint: Default::default(),
        handle,
        writer: Mutex::new(None),
        closed: watch::channel(false).0,
        dead,
        _chain: vec![],
        sftp: Mutex::new(None),
        cwd: Mutex::new(None),
        encoding: Mutex::new(SessionEncoding::Utf8),
    };
    Ok((Arc::new(session), rx))
}

#[tokio::test]
async fn cancelling_a_log_channel_leaves_the_connection_usable() -> Result<()> {
    timeout(Duration::from_secs(8), async {
        let (session, mut signals) = fixture().await?;
        let connection = LogConnection(Arc::downgrade(&session));
        let log = connection.clone();
        let (tx, mut rx) = mpsc::channel(2);
        let reader = tokio::spawn(async move {
            log.follow(
                LogSource::Journal {
                    unit: "example.service".into(),
                    label: "example".into(),
                },
                tx,
            )
            .await
        });
        assert!(matches!(rx.recv().await, Some(LogFrame::Started)));
        assert!(
            matches!(rx.recv().await, Some(LogFrame::Data(bytes)) if bytes == "日志\n".as_bytes())
        );
        drop(rx);
        reader.await??;
        assert!(signals.recv().await.is_some());
        let result = connection.inventory().await?;
        assert!(result.units?.stdout.contains("example.service"));
        assert_eq!(result.containers?.exit_code, Some(127));
        session.mark_dead();
        assert!(connection.inventory().await.is_err());
        Ok::<_, anyhow::Error>(())
    })
    .await?
}
