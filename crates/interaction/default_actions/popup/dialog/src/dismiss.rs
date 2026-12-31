// Copyright The Chromium Authors. BSD license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: html_dialog_element.cc:274-375.
// The document retains the actual stacks and pointerdown identities. Every
// lifecycle call releases the query borrow before invoking script.
use crate::{DialogInput, PointerDomError};
use dom_values::popup_types::*;
use interaction_event_dispatch::core::dom::events::event::EventInterface;
use interaction_event_dispatch::core::dom::events::event::EventTargetRef;
use interaction_event_dispatch::core::events::pointer_event::PointerEventRef;
// Source: html_dialog_element.cc:274-301.
fn FindNearestDialog(
    e: &DialogInput<'_>,
    target: u64,
    x: f64,
    y: f64,
) -> Result<Option<u64>, PointerDomError> {
    let dialog = if e.IsOpenAndActiveDialog(target) {
        Some(target)
    } else {
        e.BackdropDialog(target)
    };
    if let Some(dialog) = dialog {
        if e.IsOpenAndActiveDialog(dialog)
            && e.DialogIsModal(dialog)
            && !e.DialogRectContains(dialog, x, y)?
        {
            return Ok(None);
        }
    }
    let mut node = Some(target);
    while let Some(current) = node {
        if e.IsOpenAndActiveDialog(current) {
            return Ok(Some(current));
        }
        node = e.frame.FlatTreeParent(current);
    }
    Ok(None)
}

// Source: html_dialog_element.cc:308-345.
fn HandleDialogLightDismiss(
    e: &DialogInput<'_>,
    event_type: &str,
    target: u64,
    x: f64,
    y: f64,
) -> Result<(), PointerDomError> {
    if e.TopmostOpenDialog().is_none() {
        return Ok(());
    }
    let ancestor = FindNearestDialog(e, target, x, y)?;
    if event_type == "pointerdown" {
        e.SetDialogPointerdownTarget(ancestor);
    } else if event_type == "pointerup" {
        let same = ancestor == e.DialogPointerdownTarget();
        e.SetDialogPointerdownTarget(None);
        if !same {
            return Ok(());
        }
        if let Some(topmost) = e.TopmostOpenDialog() {
            if ancestor != Some(topmost) && e.DialogClosedBy(topmost) == ClosedByState::Any {
                e.RequestDialogClose(topmost)?;
            }
        }
    }
    Ok(())
}

// Source: html_dialog_element.cc:349-375.
pub(super) fn HandleDialogLightDismissForClick(
    e: &DialogInput<'_>,
    down: (u64, f64, f64),
    up: (u64, f64, f64),
) -> Result<(), PointerDomError> {
    if e.TopmostOpenDialog().is_none() {
        return Ok(());
    }
    let down = FindNearestDialog(e, down.0, down.1, down.2)?;
    let up = FindNearestDialog(e, up.0, up.1, up.2)?;
    if down == up {
        if let Some(topmost) = e.TopmostOpenDialog() {
            if down != Some(topmost) && e.DialogClosedBy(topmost) == ClosedByState::Any {
                e.RequestDialogClose(topmost)?;
            }
        }
    }
    Ok(())
}

impl DialogInput<'_> {
    fn TopmostOpenDialog(&self) -> Option<u64> {
        self.frame
            .Read(|d| d.PopupLifecycleState().all_open_dialogs.last().copied())
    }
    fn BackdropDialog(&self, node: u64) -> Option<u64> {
        self.frame.Read(|d| {
            let node = d.FindNodeById(node)?;
            let facts = d.PseudoElementFacts(node)?;
            (facts.pseudo_id
                == layout_style::style::computed_style_constants::PseudoId::kPseudoIdBackdrop
                && d.Node(facts.originating_element).IsHTMLElement("dialog"))
            .then(|| d.Node(facts.originating_element).Id())
        })
    }
    pub(super) fn IsOpenAndActiveDialog(&self, node: u64) -> bool {
        self.frame.Read(|d| {
            d.IsActive()
                && d.FindNodeById(node).is_some_and(|node| {
                    d.Node(node).IsHTMLElement("dialog")
                        && d.Node(node).FindAttribute("open").is_some()
                        && d.IsConnectedToDocument(node)
                })
        })
    }
    pub(super) fn DialogIsModal(&self, node: u64) -> bool {
        self.frame.Read(|d| {
            d.FindNodeById(node)
                .is_some_and(|node| d.DialogIsModal(node))
        })
    }
    /// HTMLDialogElement's light-dismiss point test (html_dialog_element.cc:
    /// 272-291): the dialog's live bounding client rect contains (x, y).
    fn DialogRectContains(&self, node: u64, x: f64, y: f64) -> Result<bool, PointerDomError> {
        self.frame.ReadLayoutForNode(node, |view| {
            let output = view
                .LayoutOutput()
                .ok_or(PointerDomError::MissingDialogGeometry(node))?;
            let Some(object) = output.Node(node) else {
                // Element::GetBoundingClientRect returns an empty DOMRect when
                // the element has no associated layout object.
                return Ok(false);
            };
            let standardized_zoom = view.dom.GetDocument().StandardizedBrowserZoomEnabled();
            let rect = object
                .HTMLBoundingClientRectForDocument(view.LayoutZoomFactor(), standardized_zoom);
            Ok(x >= rect.x() as f64
                && x < rect.right() as f64
                && y >= rect.y() as f64
                && y < rect.bottom() as f64)
        })
    }
    fn DialogPointerdownTarget(&self) -> Option<u64> {
        self.frame
            .Read(|d| d.PopupLifecycleState().dialog_pointerdown_target)
    }
    fn SetDialogPointerdownTarget(&self, target: Option<u64>) {
        self.frame
            .Write(|d| d.PopupLifecycleStateMut().dialog_pointerdown_target = target);
    }
    pub(super) fn DialogClosedBy(&self, node: u64) -> ClosedByState {
        self.frame.Read(|d| {
            let Some(index) = d.FindNodeById(node) else {
                return ClosedByState::None;
            };
            match d
                .Node(index)
                .FindAttribute("closedby")
                .map(|a| a.value.to_ascii_lowercase())
                .as_deref()
            {
                Some("any") => ClosedByState::Any,
                Some("none") => ClosedByState::None,
                Some("closerequest") => ClosedByState::CloseRequest,
                _ if d.DialogIsModal(index) => ClosedByState::CloseRequest,
                _ => ClosedByState::None,
            }
        })
    }
    /// HTMLDialogElement::HandleDialogLightDismiss (html_dialog_element.cc),
    /// from PointerEventManager on pointerdown / pointerup.
    pub(super) fn HandleDialogLightDismiss(
        &self,
        event: &PointerEventRef,
        target: &EventTargetRef,
    ) -> Result<(), PointerDomError> {
        let Some(target) = self.frame.Id(target) else {
            return Ok(());
        };
        let (kind, x, y) = {
            let event = event.borrow();
            (
                event.BaseEvent().r#type().to_owned(),
                event.clientX(),
                event.clientY(),
            )
        };
        self::HandleDialogLightDismiss(self, &kind, target, x, y)
    }
}
