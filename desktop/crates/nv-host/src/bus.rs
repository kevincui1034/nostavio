//! The event bus: durable events are written to the journal (getting their `seq`) before they
//! are broadcast; ephemeral events are broadcast with `seq = 0`. Every connection that sent
//! `subscribe` forwards the broadcast to its socket.

use std::sync::{Arc, Mutex};

use nv_core::Timestamp;
use nv_proto::{Event, EventEnvelope};
use nv_store::Store;
use tokio::sync::broadcast;

/// Broadcast capacity; a client that falls further behind is caught up from the journal.
pub const BUS_CAPACITY: usize = 1024;

#[derive(Clone)]
pub struct EventBus {
    store: Arc<Mutex<Store>>,
    tx: broadcast::Sender<EventEnvelope>,
}

#[derive(Debug, thiserror::Error)]
pub enum BusError {
    #[error("journal: {0}")]
    Store(#[from] nv_store::StoreError),
    #[error("cannot serialize the event: {0}")]
    Json(#[from] serde_json::Error),
    #[error("the store lock is poisoned")]
    Poisoned,
}

impl EventBus {
    pub fn new(store: Arc<Mutex<Store>>) -> EventBus {
        let (tx, _) = broadcast::channel(BUS_CAPACITY);
        EventBus { store, tx }
    }

    /// Journal (when durable) and broadcast one event.
    pub fn publish(&self, event: Event, at: Timestamp) -> Result<EventEnvelope, BusError> {
        let seq = if event.is_durable() {
            let json = serde_json::to_string(&event)?;
            let store = self.store.lock().map_err(|_| BusError::Poisoned)?;
            store.append_event(at, event.name(), &json)?
        } else {
            0
        };
        let env = EventEnvelope { seq, at, event };
        // No subscribers is fine.
        let _ = self.tx.send(env.clone());
        Ok(env)
    }

    pub fn subscribe(&self) -> broadcast::Receiver<EventEnvelope> {
        self.tx.subscribe()
    }

    /// Durable events after `since`, from the journal, oldest first.
    pub fn replay(&self, since: u64, limit: u32) -> Result<Vec<EventEnvelope>, BusError> {
        let store = self.store.lock().map_err(|_| BusError::Poisoned)?;
        let rows = store.events_since(since, limit)?;
        drop(store);
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            match serde_json::from_str::<Event>(&r.json) {
                Ok(event) => out.push(EventEnvelope {
                    seq: r.seq,
                    at: r.at,
                    event,
                }),
                // An event this build cannot read (written by a newer host): skip, keep going.
                Err(e) => {
                    tracing::warn!(seq = r.seq, kind = %r.kind, "skipping unreadable journal event: {e}")
                }
            }
        }
        Ok(out)
    }

    pub fn head_seq(&self) -> Result<u64, BusError> {
        let store = self.store.lock().map_err(|_| BusError::Poisoned)?;
        Ok(store.head_seq()?)
    }
}
