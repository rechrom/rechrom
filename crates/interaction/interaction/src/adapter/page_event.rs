//! Page's existing event contract projects the canonical translated owner.
//!
//! Keep a single binding type for native managers and ordinary Page dispatch;
//! every event is the dispatched Blink Event itself.
pub use super::event::{
    EventListenerDispatcher, EventListenerInterest, EventListenerInterestRef,
    EventListenerInvocation, EventListenerResult, EventPhase, EventType, EventTypeName,
    NextEventIdentity,
};
