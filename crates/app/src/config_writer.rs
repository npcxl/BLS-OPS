//! Serialize UI preference writes away from the window thread. Coalesce bursts,
//! with a final synchronous barrier on shutdown so the last bounds always win.
use crate::config::{AppConfig, ConfigStore};
use std::{sync::mpsc, thread, time::Duration};

pub(crate) struct ConfigWriter {
    tx: Option<mpsc::Sender<AppConfig>>,
    worker: Option<thread::JoinHandle<()>>,
    store: ConfigStore,
}
impl ConfigWriter {
    pub fn new(store: ConfigStore) -> Self {
        let (tx, rx) = mpsc::channel::<AppConfig>();
        let output = store.clone();
        let worker = thread::Builder::new()
            .name("ui-config".into())
            .spawn(move || {
                while let Ok(mut next) = rx.recv() {
                    while let Ok(newer) = rx.recv_timeout(Duration::from_millis(85)) {
                        next = newer;
                    }
                    if let Err(error) = output.save(&next) {
                        log::warn!("保存配置失败: {error}");
                    }
                }
            })
            .map_err(|e| log::warn!("配置写入线程启动失败: {e}"))
            .ok();
        Self {
            tx: Some(tx),
            worker,
            store,
        }
    }
    pub fn queue(&self, config: &AppConfig) {
        if let Some(tx) = self.tx.as_ref() {
            if tx.send(config.clone()).is_err() {
                if let Err(e) = self.store.save(config) {
                    log::warn!("保存配置失败: {e}");
                }
            }
        }
    }
    pub fn finish(&mut self, config: &AppConfig) {
        self.queue(config);
        self.tx.take();
        if let Some(worker) = self.worker.take() {
            if worker.join().is_err() {
                let _ = self.store.save(config);
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shutdown_flushes_last_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(dir.path().join("ui.json"));
        let mut writer = ConfigWriter::new(store.clone());
        let mut config = AppConfig::default();
        for i in 200..360 {
            config.ui.sidebar_width = i as f32;
            writer.queue(&config);
        }
        config.ui.sidebar_visible = false;
        writer.finish(&config);
        assert_eq!(store.load(), config);
    }
}
