//! Chromium `third_party/blink/renderer/core/frame/intervention.h` and
//! `intervention.cc:22-56` (revision 6c1d401fcca5e1b0030563a90c2f2bba168e0c15):
//! console message plus Reporting API report for a browser intervention.
//!
//! Blink reaches the LocalFrame through the event's LocalDOMWindow; here the
//! Window's frame owners are the live `DomEventTargets` registry that holds
//! that Window, its ReportingContext supplement and its console storage.

use std::rc::Rc;

use crate::core::dom::events::node_event_targets::DomEventTargets;
use crate::core::events::ui_event::AbstractViewRef;
use crate::core::frame::{
    intervention_report_body::InterventionReportBody, location_report_body::ReportLocation,
    report::Report, report_body::ReportBody,
};
use crate::core::inspector::console_message::{
    ConsoleMessage, ConsoleMessageLevel, ConsoleMessageSource,
};

pub struct Intervention;

impl Intervention {
    /// intervention.cc:22-35. `view` is the LocalDOMWindow whose frame
    /// reports; a non-Window view or a detached frame reports nothing
    /// (`!frame || !frame->Client()`).
    pub fn GenerateReport(
        targets: &DomEventTargets,
        view: &AbstractViewRef,
        id: &str,
        message: &str,
        location: ReportLocation,
    ) {
        if !Self::HasLocalFrame(targets, view) {
            return;
        }
        // LocalDOMWindow::AddConsoleMessage(kIntervention, kError, message);
        // the window does not discard duplicates.
        targets.ConsoleMessageStorage().AddConsoleMessage(
            Rc::new(ConsoleMessage {
                source: ConsoleMessageSource::Intervention,
                level: ConsoleMessageLevel::Error,
                message: message.into(),
                location: location.clone(),
                nodes: Vec::new(),
            }),
            false,
        );
        Self::GenerateReportWithoutAdditionalConsoleWarning(targets, view, id, message, location);
    }

    /// intervention.cc:38-56.
    pub fn GenerateReportWithoutAdditionalConsoleWarning(
        targets: &DomEventTargets,
        view: &AbstractViewRef,
        id: &str,
        message: &str,
        location: ReportLocation,
    ) {
        if !Self::HasLocalFrame(targets, view) {
            return;
        }
        let Some(context) = targets.ReportingContextForView(view) else {
            return;
        };
        let url = targets.ReadDocument(|document| document.DocumentURL().to_string());
        let report = Rc::new(Report {
            url,
            body: ReportBody::Intervention(InterventionReportBody {
                id: id.into(),
                message: message.into(),
                location,
            }),
        });
        // ReportingContext::From(window)->QueueReport(report).
        context.QueueReport(report);
    }

    /// DynamicTo<LocalDOMWindow>(view) && window->GetFrame() (frame->Client()
    /// is the attached frame of the registry's Window).
    fn HasLocalFrame(targets: &DomEventTargets, view: &AbstractViewRef) -> bool {
        let target: crate::core::dom::events::event::EventTargetRef = view.clone();
        targets.WindowDocumentNode(&target).is_some() && targets.WindowDocument().IsAttached()
    }
}
