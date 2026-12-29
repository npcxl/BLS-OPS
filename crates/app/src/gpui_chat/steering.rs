//! Supplemental text is consumed only by the next decision of this particular run.
//! Cancellation and receipt share a single critical section, so the same text can't
//! also be replayed as a new turn on completion.
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use uuid::Uuid;

/// A local timeline receipt, never sent to a server as a tool invocation.
pub(crate) const RECEIPT: &str = "user_supplement";

pub(crate) fn is_receipt(step: &rust_ops_common::events::AgentToolStep) -> bool {
    // Invalid, model-supplied tool names are recorded as failed calls.
    // They must never be promoted to instructions from the user.
    step.tool == RECEIPT && step.status == rust_ops_common::events::AgentToolStatus::Succeeded
}

#[derive(Clone, Default)]
pub struct Mailbox(Arc<Mutex<Vec<Packet>>>);

struct Packet {
    id: Uuid,
    text: String,
    sent: Instant,
}

impl Mailbox {
    pub(super) fn offer(&self, id: Uuid, text: String) {
        self.0.lock().unwrap().push(Packet {
            id,
            text: rust_ops_common::opskey::mask(&text),
            sent: Instant::now(),
        });
    }
    pub(super) fn pending(&self, id: Uuid) -> bool {
        self.0.lock().unwrap().iter().any(|p| p.id == id)
    }
    pub(super) fn withdraw(&self, id: Uuid) -> bool {
        let mut q = self.0.lock().unwrap();
        if let Some(i) = q.iter().position(|p| p.id == id) {
            q.remove(i);
            true
        } else {
            false
        }
    }
    pub(crate) fn ready(&self) -> bool {
        self.0
            .lock()
            .unwrap()
            .iter()
            .any(|packet| packet.sent.elapsed() < Duration::from_secs(60))
    }

    pub(crate) fn receive(&self) -> Vec<String> {
        let mut q = self.0.lock().unwrap();
        let mut text = Vec::new();
        q.retain_mut(|packet| {
            if packet.sent.elapsed() >= Duration::from_secs(60) {
                return true;
            }
            text.push(std::mem::take(&mut packet.text));
            false
        });
        text
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn supplemental_input_is_consumed_once_by_its_own_runner() {
        let inbox = Mailbox::default();
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        inbox.offer(a, "only inspect".into());
        inbox.offer(b, "cancel".into());
        assert!(inbox.ready());
        assert!(inbox.withdraw(b));
        assert!(Mailbox::default().receive().is_empty());
        assert_eq!(inbox.clone().receive(), ["only inspect"]);
        assert!(!inbox.ready());
        assert!(!inbox.withdraw(a));
        assert!(inbox.receive().is_empty());
    }
    #[test]
    fn expired_packets_remain_with_the_user() {
        let inbox = Mailbox::default();
        let a = Uuid::new_v4();
        inbox.offer(a, "pending".into());
        inbox.0.lock().unwrap()[0].sent -= Duration::from_secs(61);
        assert!(inbox.receive().is_empty());
        assert!(!inbox.ready());
        assert!(inbox.withdraw(a));
    }
}
