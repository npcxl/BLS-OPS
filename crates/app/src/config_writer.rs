//! Serialize UI preference writes away from the window thread. Coalesce bursts,
//! with a final synchronous barrier on shutdown so the last bounds always win.
use crate::config::{AppConfig, ConfigStore};
use std::{sync::mpsc, thread, time::Duration};

type Receipt = async_channel::Sender<bool>;
type Snapshot = (AppConfig, Option<Receipt>);

pub(crate) struct ConfigWriter {
    tx: Option<mpsc::Sender<Snapshot>>,
    worker: Option<thread::JoinHandle<()>>,
    store: ConfigStore,
}
impl ConfigWriter {
    pub fn new(store: ConfigStore) -> Self {
        let (tx, rx) = mpsc::channel::<Snapshot>();
        let output = store.clone();
        let worker = thread::Builder::new()
            .name("ui-config".into())
            .spawn(move || {
                while let Ok(mut next) = rx.recv() {
                    while next.1.is_none() {
                        match rx.recv_timeout(Duration::from_millis(85)) {
                            Ok(newer) => next = newer,
                            Err(_) => break,
                        }
                    }
                    let result = output.save(&next.0);
                    if let Some(receipt) = next.1 {
                        let _ = receipt.try_send(result.is_ok());
                    }
                    if let Err(error) = result {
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
            if tx.send((config.clone(), None)).is_err() {
                if let Err(e) = self.store.save(config) {
                    log::warn!("保存配置失败: {e}");
                }
            }
        }
    }
    // A deletion must not report success before its snapshot is on disk.
    pub fn save_confirmed(&self, config: &AppConfig) -> async_channel::Receiver<bool> {
        let (tx, rx) = async_channel::bounded(1);
        if let Some(queue) = &self.tx {
            let _ = queue.send((config.clone(), Some(tx)));
        }
        rx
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
    fn deletion_barrier_reports_success_and_io_errors() {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(dir.path().join("settings.json"));
        let writer = ConfigWriter::new(store.clone());
        let mut config = AppConfig::default();
        writer.queue(&config);
        config.ui.sidebar_visible = false;
        assert!(writer.save_confirmed(&config).recv_blocking().unwrap());
        assert_eq!(store.load(), config);
        let failed = ConfigWriter::new(ConfigStore::new(dir.path().join("settings.json/bad")));
        assert!(!failed.save_confirmed(&config).recv_blocking().unwrap());
    }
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
