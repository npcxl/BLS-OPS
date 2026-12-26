//! Each PTY owns a new channel on an already authenticated session.
use crate::SshSessionManager;
use anyhow::{bail, Result};
use russh::ChannelMsg;
use tokio::time::{timeout, Duration};
pub enum ShellInput {
    Data(Vec<u8>),
    Size(u32, u32),
}
impl SshSessionManager {
    pub async fn shell(
        &self,
        key: &str,
        mut input: tokio::sync::mpsc::Receiver<ShellInput>,
        output: async_channel::Sender<Vec<u8>>,
        cols: u32,
        rows: u32,
    ) -> Result<()> {
        let session = self.get(key).await?;
        let mut channel = timeout(Duration::from_secs(12), async {
            let channel = session.handle.channel_open_session().await?;
            channel
                .request_pty(true, "xterm-256color", cols, rows, 0, 0, &[])
                .await?;
            channel.request_shell(true).await?;
            Ok::<_, anyhow::Error>(channel)
        })
        .await??;
        loop {
            tokio::select! {
                msg=input.recv()=>match msg {
                    Some(ShellInput::Data(bytes))=>channel.data_bytes(bytes).await?,
                    Some(ShellInput::Size(cols,rows))=>channel.window_change(cols,rows,0,0).await?,
                    None=>break,
                },
                msg=channel.wait()=>match msg{
                    Some(ChannelMsg::Data{data}|ChannelMsg::ExtendedData{data,..})=>{
                        if output.send(data.to_vec()).await.is_err(){break}
                    }
                    Some(ChannelMsg::ExitStatus{exit_status}) if exit_status!=0=>bail!("Shell 退出码 {exit_status}"),
                    None|Some(ChannelMsg::Close|ChannelMsg::Eof)=>break,
                    Some(ChannelMsg::Failure)=>bail!("服务器拒绝打开终端"),
                    _=>{}
                }
            }
        }
        let _ = channel.close().await;
        Ok(())
    }
}
