//! A single polled result for executor tasks that already have a wake callback.
//! There are exactly two owners. Consuming the sender publishes the result
//! before the caller wakes the receiver. Dropping it instead signals failure.
use std::sync::{mpsc::TryRecvError, Arc, Mutex};

pub struct Sender<T>(Arc<Mutex<Option<T>>>);
pub struct Receiver<T>(Arc<Mutex<Option<T>>>);

pub fn channel<T>() -> (Sender<T>, Receiver<T>) {
    let slot = Arc::new(Mutex::new(None));
    (Sender(slot.clone()), Receiver(slot))
}

impl<T> Sender<T> {
    pub fn is_closed(&self) -> bool {
        Arc::strong_count(&self.0) == 1
    }

    pub fn send(self, value: T) -> Result<(), T> {
        if self.is_closed() {
            return Err(value);
        }
        // Only the sender ever locks. The mutex lets us share a Send-only
        // payload (including a panic) without unsafe interior mutability.
        *self.0.lock().unwrap() = Some(value);
        Ok(())
    }
}

impl<T> Receiver<T> {
    pub fn ready(value: T) -> Self {
        Self(Arc::new(Mutex::new(Some(value))))
    }

    pub fn try_recv(&mut self) -> Result<T, TryRecvError> {
        // Exclusive access becomes possible only after the sender is gone.
        let slot = Arc::get_mut(&mut self.0).ok_or(TryRecvError::Empty)?;
        slot.get_mut()
            .unwrap()
            .take()
            .ok_or(TryRecvError::Disconnected)
    }
}
