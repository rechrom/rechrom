// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/page/validation_message_client_impl.cc
// (ShowValidationMessage, HideValidationMessage, DidChangeFocusTo,
// DocumentDetached, CheckAnchorStatus, LayoutOverlay / UpdatePrePaint) and
// validation_message_client.h.
//
//! ValidationMessageClientImpl: the Page's one validation bubble. A form
//! control's ListedElement asks it to show or hide its message (the
//! OutputUnit's validation effects); each lifecycle re-checks the anchor
//! (CheckAnchorStatus) and re-lays the bubble out over the anchor's visible
//! rect in the local root (LayoutOverlay). The overlay itself (its own Page
//! and surface) is the embedder's: the bubble's placement and text leave as
//! [`ValidationMessageOutput`] values, the AXObjectCache visibility
//! notification included. Any frame of the Page may own the anchor; its rect
//! maps up through each frame owner's embedded content box to the local
//! root, as LocalFrameView::ConvertToRootFrame does.

#![allow(non_snake_case)]

use std::{cell::RefCell, collections::HashMap, rc::Rc, sync::Arc};

pub use interaction_hit_testing::core::dom::node::InteractionDocument;
use interaction_hit_testing::frame::{FrameHost, LifecycleTarget};
pub use interaction_hit_testing::frame::{FrameHostBinding, InteractionFrameId};

/// ListedElement supplies the current text. A control that no longer exists
/// needs an immediate dismissal, while a valid control can fade out.
pub enum ControlMessage {
    Unavailable,
    Hidden,
    Invalid {
        message: Rc<[u16]>,
        sub_message: Rc<[u16]>,
    },
}

// Kept: ListedElement::validationMessage and validationSubMessage, used by
// ValidationMessageClientImpl::CheckAnchorStatus (validation_message_client_impl.cc).
pub trait ValidationMessageSource {
    fn Message(&self, document: &InteractionDocument, control: u64) -> ControlMessage;
}

/// Each attached document lends its identity, geometry and validity source.
/// The Page releases the binding on LocalFrame::Detach.
pub struct ValidationMessageFrame {
    pub binding: FrameHostBinding,
    pub document: dom::Node,
    pub controls: Rc<dyn ValidationMessageSource>,
}

// Kept: Page::GetValidationMessageClient (validation_message_client.h).
pub trait IValidationMessageEngine {
    fn SetSink(&self, sink: ValidationMessageSink);
    fn AttachFrame(&self, frame: ValidationMessageFrame);
    fn FrameDetached(&self, frame: InteractionFrameId);
    fn ShowValidationMessage(
        &self,
        document: u128,
        control: u64,
        message: &[u16],
        sub_message: &[u16],
    );
    fn HideValidationMessage(&self, document: u128, control: u64);
    fn HideValidationMessageImmediately(&self);
    fn DidChangeFocusTo(&self, frame: InteractionFrameId, focused: Option<u64>);
    fn UpdatePrePaint(&self);
}

/// The anchor's visible rect in the local root, in CSS pixels
/// (ValidationMessageClientImpl::LayoutOverlay's anchor_in_viewport).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ValidationMessageRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// The overlay's update: show (or move) the bubble at `anchor` with
/// `message`, or hide it.
#[derive(Clone, Debug, PartialEq)]
pub enum ValidationMessageUpdate {
    Show {
        control: u64,
        anchor: ValidationMessageRect,
        message: Arc<[u16]>,
    },
    Hide {
        control: u64,
        immediate: bool,
    },
}

/// AXObjectCache::HandleValidationMessageVisibilityChanged: a show carries
/// the alert text; a hide clears the control's validation alert.
#[derive(Clone, Debug, PartialEq)]
pub struct ValidationMessageVisibility {
    pub sequence: u64,
    pub control: u64,
    pub visible: bool,
    pub message: Arc<[u16]>,
}

/// What leaves the client for the embedder's overlay and AX owner.
#[derive(Clone, Debug, PartialEq)]
pub enum ValidationMessageOutput {
    Update(ValidationMessageUpdate),
    Visibility(ValidationMessageVisibility),
}

/// The embedder's side of the validation overlay (ChromeClient's
/// validation-message page popup and the AXObjectCache).
pub type ValidationMessageSink = Rc<dyn Fn(ValidationMessageOutput)>;

// The overlay shows one alert text. Keep InputType's title sub-message on
// its own line, as the overlay's two message elements stack them
// (validation_message_overlay_delegate.cc).
fn ValidationAlertText(message: &[u16], sub_message: &[u16]) -> Arc<[u16]> {
    if sub_message.is_empty() {
        return Arc::from(message);
    }
    message
        .iter()
        .copied()
        .chain([b'\n' as u16])
        .chain(sub_message.iter().copied())
        .collect::<Vec<_>>()
        .into()
}

/// validation_message_client_impl.h current_anchor_ and its message.
struct VisibleValidationAnchor {
    control: u64,
    frame: InteractionFrameId,
    /// The Document of the anchor (its root node identity).
    document: dom::Node,
    /// ElementInternals' validation-anchor revision when it was shown.
    anchor_revision: u64,
    anchor: ValidationMessageRect,
    message: Arc<[u16]>,
}

/// One frame's anchor facts at a lifecycle point.
struct AnchorFacts {
    document: dom::Node,
    revision: u64,
    rect: ValidationMessageRect,
}

/// Page::GetValidationMessageClient.
#[derive(Default)]
pub struct ValidationMessageEngine {
    frames: RefCell<HashMap<InteractionFrameId, ValidationMessageFrame>>,
    visible: RefCell<Option<VisibleValidationAnchor>>,
    /// The last AX visibility notification's sequence.
    sequence: std::cell::Cell<u64>,
    sink: RefCell<Option<ValidationMessageSink>>,
}

impl IValidationMessageEngine for ValidationMessageEngine {
    /// The embedder's overlay and AX owner, installed once with the Page.
    fn SetSink(&self, sink: ValidationMessageSink) {
        *self.sink.borrow_mut() = Some(sink);
    }

    fn AttachFrame(&self, frame: ValidationMessageFrame) {
        self.frames.borrow_mut().insert(frame.binding.frame, frame);
    }

    /// ValidationMessageClientImpl::DocumentDetached for `frame`'s Document
    /// (LocalFrame::Detach): its anchor goes with it.
    fn FrameDetached(&self, frame: InteractionFrameId) {
        self.frames.borrow_mut().remove(&frame);
        if self
            .visible
            .borrow()
            .as_ref()
            .is_some_and(|visible| visible.frame == frame)
        {
            self.HideValidationMessageImmediately();
        }
    }

    /// ValidationMessageClientImpl::ShowValidationMessage
    /// (validation_message_client_impl.cc): the ListedElement of
    /// `document`'s control `control` reports its message. Focus and report
    /// ordering belong to ListedElement and completed before this call.
    fn ShowValidationMessage(
        &self,
        document: u128,
        control: u64,
        message: &[u16],
        sub_message: &[u16],
    ) {
        let Some(frame) = self.FrameOfDocument(document) else {
            return;
        };
        if message.is_empty() {
            self.HideValidationMessageFor(frame, control);
            return;
        }
        let Some(facts) = self.AnchorFacts(frame, control) else {
            return;
        };
        self.HideValidationMessageImmediately();
        let message = ValidationAlertText(message, sub_message);
        *self.visible.borrow_mut() = Some(VisibleValidationAnchor {
            control,
            frame,
            document: facts.document,
            anchor_revision: facts.revision,
            anchor: facts.rect,
            message: message.clone(),
        });
        self.Emit(ValidationMessageOutput::Update(
            ValidationMessageUpdate::Show {
                control,
                anchor: facts.rect,
                message: message.clone(),
            },
        ));
        self.NotifyVisibility(control, true, message);
    }

    /// ValidationMessageClientImpl::HideValidationMessage for `document`'s
    /// control `control`: only its own bubble hides.
    fn HideValidationMessage(&self, document: u128, control: u64) {
        let Some(frame) = self.FrameOfDocument(document) else {
            return;
        };
        self.HideValidationMessageFor(frame, control);
    }

    /// HideValidationMessageImmediately: the Page lost activation, a new
    /// message replaces the bubble or its frame went away.
    fn HideValidationMessageImmediately(&self) {
        self.Hide(true);
    }

    /// ValidationMessageClientImpl::DidChangeFocusTo: focus moving off the
    /// anchor hides the bubble.
    fn DidChangeFocusTo(&self, frame: InteractionFrameId, focused: Option<u64>) {
        if self
            .visible
            .borrow()
            .as_ref()
            .is_some_and(|visible| visible.frame != frame || Some(visible.control) != focused)
        {
            self.HideValidationMessageImmediately();
        }
    }

    /// CheckAnchorStatus and LayoutOverlay after `frame`'s lifecycle
    /// (ValidationMessageClientImpl::UpdatePrePaint): a replaced Document, a
    /// changed anchor or a control that became valid hides the bubble; a
    /// moved anchor or a changed message moves it.
    fn UpdatePrePaint(&self) {
        let Some((control, frame, identity, anchor_revision)) = self
            .visible
            .borrow()
            .as_ref()
            .map(|v| (v.control, v.frame, v.document, v.anchor_revision))
        else {
            return;
        };
        let source = self
            .frames
            .borrow()
            .get(&frame)
            .filter(|entry| entry.document == identity)
            .map(|entry| (entry.binding.clone(), entry.controls.clone()));
        let Some((binding, controls)) = source else {
            self.HideValidationMessageImmediately();
            return;
        };
        let document = binding
            .ReadView(|view| {
                (view.dom.GetDocument().RootHandle() == identity).then(|| view.document.clone())
            })
            .ok()
            .flatten();
        let Some(document) = document else {
            self.HideValidationMessageImmediately();
            return;
        };
        let (message, sub_message) = match controls.Message(&document, control) {
            ControlMessage::Unavailable => {
                self.HideValidationMessageImmediately();
                return;
            }
            ControlMessage::Hidden => {
                self.Hide(false);
                return;
            }
            ControlMessage::Invalid {
                message,
                sub_message,
            } => (message, sub_message),
        };
        let Some(facts) = self.AnchorFacts(frame, control) else {
            self.Hide(false);
            return;
        };
        if facts.document != identity || facts.revision != anchor_revision {
            self.HideValidationMessageImmediately();
            return;
        }
        let message = ValidationAlertText(&message, &sub_message);
        let (update, message_changed) = {
            let mut visible = self.visible.borrow_mut();
            let Some(visible) = visible.as_mut() else {
                return;
            };
            if facts.rect == visible.anchor && message == visible.message {
                return;
            }
            let message_changed = message != visible.message;
            visible.anchor = facts.rect;
            visible.message = message.clone();
            (
                ValidationMessageUpdate::Show {
                    control,
                    anchor: facts.rect,
                    message: message.clone(),
                },
                message_changed,
            )
        };
        self.Emit(ValidationMessageOutput::Update(update));
        if message_changed {
            self.NotifyVisibility(control, true, message);
        }
    }
}

impl ValidationMessageEngine {
    fn Emit(&self, output: ValidationMessageOutput) {
        let sink = self.sink.borrow().clone();
        if let Some(sink) = sink {
            sink(output);
        }
    }

    /// The attached root already identifies its Document. Resolving a control
    /// needs no frame view or temporary list of frame identifiers.
    fn FrameOfDocument(&self, document: u128) -> Option<InteractionFrameId> {
        self.frames
            .borrow()
            .iter()
            .find_map(|(&frame, entry)| (entry.document.Identity() == document).then_some(frame))
    }

    fn HideValidationMessageFor(&self, frame: InteractionFrameId, control: u64) {
        if self
            .visible
            .borrow()
            .as_ref()
            .is_some_and(|visible| visible.frame == frame && visible.control == control)
        {
            self.Hide(false);
        }
    }

    fn Hide(&self, immediate: bool) {
        let visible = self.visible.borrow_mut().take();
        if let Some(visible) = visible {
            self.Emit(ValidationMessageOutput::Update(
                ValidationMessageUpdate::Hide {
                    control: visible.control,
                    immediate,
                },
            ));
            self.NotifyVisibility(visible.control, false, Arc::from([]));
        }
    }

    fn NotifyVisibility(&self, control: u64, visible: bool, message: Arc<[u16]>) {
        let sequence = self.sequence.get().saturating_add(1);
        self.sequence.set(sequence);
        self.Emit(ValidationMessageOutput::Visibility(
            ValidationMessageVisibility {
                sequence,
                control,
                visible,
                message,
            },
        ));
    }

    /// The anchor of `frame`'s control `control` (ElementInternals'
    /// validation anchor, or the control) after Document::
    /// UpdateStyleAndLayout: its Document, revision and visible rect in the
    /// local root. None when the control or its anchor left the active
    /// Document or has no visible box.
    fn AnchorFacts(&self, frame: InteractionFrameId, control: u64) -> Option<AnchorFacts> {
        let (binding, root) = {
            let frames = self.frames.borrow();
            let entry = frames.get(&frame)?;
            (entry.binding.clone(), entry.document)
        };
        binding
            .UpdateLifecycle(LifecycleTarget::StyleAndLayout)
            .ok()?;
        // Lifecycle work can detach the frame or replace its Document.
        if self.frames.borrow().get(&frame)?.document != root {
            return None;
        }
        let (document, revision, rect, zoom) = binding
            .ReadView(|view| {
                let document = view.dom.GetDocument();
                if document.RootHandle() != root {
                    return None;
                }
                let index = document.FindNodeById(control)?;
                if !document.IsActive() || !document.IsConnectedToDocument(index) {
                    return None;
                }
                let anchor = document.ElementInternalsValidationAnchor(index);
                if !document.IsConnectedToDocument(anchor) {
                    return None;
                }
                let rect = view
                    .LayoutOutput()?
                    .Node(document.Node(anchor).Id())?
                    .VisibleBoundsInFrame()?;
                Some((
                    document.RootHandle(),
                    document.ElementInternalsValidationAnchorRevision(index),
                    rect,
                    view.view.layout_zoom_factor,
                ))
            })
            .ok()
            .flatten()?;
        let rect = self.MapRectToLocalRoot(&*binding.host, frame, rect)?;
        let zoom = zoom.max(f64::MIN_POSITIVE);
        Some(AnchorFacts {
            document,
            revision,
            rect: ValidationMessageRect {
                x: f64::from(rect.x()) / zoom,
                y: f64::from(rect.y()) / zoom,
                width: f64::from(rect.width()) / zoom,
                height: f64::from(rect.height()) / zoom,
            },
        })
    }

    /// LocalFrameView::ConvertToRootFrame of a rect in `frame`: through each
    /// frame owner's embedded content box and its parent's visual-rect and
    /// clip chain, up to the local root.
    fn MapRectToLocalRoot(
        &self,
        host: &dyn FrameHost,
        frame: InteractionFrameId,
        mut rect: gfx::RectF,
    ) -> Option<gfx::RectF> {
        let mut frame = frame;
        while let Some(parent) = host.Parent(frame) {
            let owner = host.OwnerElement(frame)?.Id();
            rect = host
                .ReadFrameView(parent, |view| {
                    view.LayoutOutput()?
                        .Node(owner)?
                        .EmbeddedContentVisibleRectInFrame(rect)
                })
                .ok()
                .flatten()?;
            frame = parent;
        }
        Some(rect)
    }
}
