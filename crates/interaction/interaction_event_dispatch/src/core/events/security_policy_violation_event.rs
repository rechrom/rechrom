//! Chromium security_policy_violation_event.{h:38-96,cc:34-91};
//! content_security_policy.cc:1234-1369,1474-1502.
use crate::core::dom::events::{
    event::{Event, EventClock, EventInterface},
    event_init::EventInit,
};
pub use weborigin::content_security_policy::CSPViolationEventData as SecurityPolicyViolationEventData;
use std::ops::{Deref, DerefMut};
pub struct SecurityPolicyViolationEvent {
    event: Event,
    data: SecurityPolicyViolationEventData,
}
impl SecurityPolicyViolationEvent {
    pub fn new(data: SecurityPolicyViolationEventData, clock: &dyn EventClock) -> Self {
        Self::WithType("securitypolicyviolation", data, clock)
    }
    pub fn WithType(
        event_type: &str,
        data: SecurityPolicyViolationEventData,
        clock: &dyn EventClock,
    ) -> Self {
        Self {
            event: Event::CreateWithInitializer(
                event_type,
                &EventInit {
                    bubbles: true,
                    cancelable: false,
                    composed: true,
                },
                clock,
            ),
            data,
        }
    }
    // Source: security_policy_violation_event.cc:33-75: the script
    // constructors. Both delegate to SecurityPolicyViolationEvent(type)
    // (Bubbles::kYes, Cancelable::kNo, ComposedMode::kComposed), so the
    // init's EventInit members are not read; each present member replaces
    // its default (the dictionary defaults are the empty string / 0 /
    // "enforce").
    #[allow(clippy::too_many_arguments)]
    pub fn FromInit(
        event_type: &str,
        document_uri: String,
        referrer: String,
        blocked_uri: String,
        violated_directive: String,
        effective_directive: String,
        original_policy: String,
        report: bool,
        source_file: String,
        line_number: i32,
        column_number: i32,
        status_code: u16,
        sample: Vec<u16>,
        clock: &dyn EventClock,
    ) -> Self {
        use weborigin::content_security_policy::{CSPHeaderType, CSPSourceLocation};
        Self::WithType(
            event_type,
            SecurityPolicyViolationEventData {
                document_node_id: None,
                document_uri,
                referrer: Some(referrer),
                blocked_uri,
                violated_directive,
                effective_directive,
                original_policy,
                disposition: if report {
                    CSPHeaderType::ReportOnly
                } else {
                    CSPHeaderType::Enforce
                },
                source_location: CSPSourceLocation::WebIDL {
                    url: source_file,
                    line: line_number,
                    column: column_number,
                },
                status_code: Some(status_code),
                sample,
                eval_hash: String::new(),
                url_hash: String::new(),
                blocked_reason: None,
            },
            clock,
        )
    }
    pub fn data(&self) -> &SecurityPolicyViolationEventData {
        &self.data
    }
}
impl Deref for SecurityPolicyViolationEvent {
    type Target = Event;
    fn deref(&self) -> &Event {
        &self.event
    }
}
impl DerefMut for SecurityPolicyViolationEvent {
    fn deref_mut(&mut self) -> &mut Event {
        &mut self.event
    }
}
impl EventInterface for SecurityPolicyViolationEvent {
    fn BaseEvent(&self) -> &Event {
        &self.event
    }
    fn BaseEventMut(&mut self) -> &mut Event {
        &mut self.event
    }
    fn InterfaceName(&self) -> &str {
        "SecurityPolicyViolationEvent"
    }
    fn AsSecurityPolicyViolationEvent(&self) -> Option<&Self> {
        Some(self)
    }
}
