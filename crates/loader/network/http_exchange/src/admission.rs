//! Shared request admission. Ordinary loads cannot occupy the reserved
//! lanes for render-blocking resources. A permit lives until EOF or cancel.
use super::HTTPRequestPriority;
use std::sync::{Arc, Mutex};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

pub struct Admission {
    slots: Arc<Semaphore>,
    priority_slots: Option<Arc<Semaphore>>,
    critical_slots: Option<Arc<Semaphore>>,
    priority_client_lanes: Arc<Mutex<Vec<usize>>>,
    critical_client_lanes: Arc<Mutex<Vec<usize>>>,
}
pub struct ClientLane {
    pub index: usize,
    available: Arc<Mutex<Vec<usize>>>,
}

impl Drop for ClientLane {
    fn drop(&mut self) {
        self.available
            .lock()
            .expect("HTTP client lane pool poisoned")
            .push(self.index);
    }
}

pub enum ScheduledClient {
    Ordinary,
    Priority(ClientLane),
    Critical(ClientLane),
}

pub struct ScheduledSlot {
    // Return the lane before releasing the permit and waking the next waiter.
    pub client: ScheduledClient,
    _permit: OwnedSemaphorePermit,
}

impl ScheduledSlot {
    fn ordinary(permit: OwnedSemaphorePermit) -> Self {
        Self {
            _permit: permit,
            client: ScheduledClient::Ordinary,
        }
    }
}

impl Admission {
    pub fn new(limit: usize) -> Self {
        let reserved = Self::reserved(limit);
        let ordinary = limit - 2 * reserved;
        Self {
            slots: Arc::new(Semaphore::new(ordinary)),
            priority_slots: (reserved > 0).then(|| Arc::new(Semaphore::new(reserved))),
            critical_slots: (reserved > 0).then(|| Arc::new(Semaphore::new(reserved))),
            priority_client_lanes: Arc::new(Mutex::new((0..reserved).rev().collect())),
            critical_client_lanes: Arc::new(Mutex::new((0..reserved).rev().collect())),
        }
    }
    pub fn available_permits(&self) -> usize {
        self.slots.available_permits()
    }

    pub fn reserved(limit: usize) -> usize {
        limit / 4
    }
    pub async fn acquire_slot(
        &self,
        priority: HTTPRequestPriority,
    ) -> Result<ScheduledSlot, tokio::sync::AcquireError> {
        if priority == HTTPRequestPriority::VeryHigh {
            if let Some(critical) = &self.critical_slots {
                return tokio::select! {
                    biased;
                    permit = critical.clone().acquire_owned() => permit.map(|permit| self.critical_slot(permit)),
                    permit = self.acquire_high_or_ordinary_slot() => permit,
                };
            }
        }
        if priority >= HTTPRequestPriority::High {
            return self.acquire_high_or_ordinary_slot().await;
        }
        self.slots
            .clone()
            .acquire_owned()
            .await
            .map(ScheduledSlot::ordinary)
    }

    async fn acquire_high_or_ordinary_slot(
        &self,
    ) -> Result<ScheduledSlot, tokio::sync::AcquireError> {
        if let Some(high) = &self.priority_slots {
            return tokio::select! {
                biased;
                permit = high.clone().acquire_owned() => permit.map(|permit| self.priority_slot(permit)),
                permit = self.slots.clone().acquire_owned() => permit.map(ScheduledSlot::ordinary),
            };
        }
        self.slots
            .clone()
            .acquire_owned()
            .await
            .map(ScheduledSlot::ordinary)
    }

    fn priority_slot(&self, permit: OwnedSemaphorePermit) -> ScheduledSlot {
        ScheduledSlot {
            _permit: permit,
            client: ScheduledClient::Priority(ClientLane {
                index: self
                    .priority_client_lanes
                    .lock()
                    .expect("HTTP priority client lane pool poisoned")
                    .pop()
                    .expect("HTTP priority permit must own a client lane"),
                available: Arc::clone(&self.priority_client_lanes),
            }),
        }
    }

    fn critical_slot(&self, permit: OwnedSemaphorePermit) -> ScheduledSlot {
        ScheduledSlot {
            _permit: permit,
            client: ScheduledClient::Critical(ClientLane {
                index: self
                    .critical_client_lanes
                    .lock()
                    .expect("HTTP critical client lane pool poisoned")
                    .pop()
                    .expect("HTTP critical permit must own a client lane"),
                available: Arc::clone(&self.critical_client_lanes),
            }),
        }
    }
}
