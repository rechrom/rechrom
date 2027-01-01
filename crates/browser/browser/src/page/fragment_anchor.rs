//! LocalFrameView's element anchor for the current Document.
//! Chromium 6c1d401f, core/page/scrolling/element_fragment_anchor.cc:35-203
//! and core/frame/local_frame_view.cc:1506-1523,1813-1822.
use super::local_frame::LocalFrame;
use super::*;

#[derive(Clone, Copy)]
pub(super) struct ElementFragmentAnchor {
    node: u64,
    needs_focus: bool,
    needs_invoke: bool,
}

impl LocalFrame {
    /// FrameLoader uses the live Document URL at FinishedParsing. A
    /// same-document navigation supplies the destination URL and, outside
    /// the Navigation API probe, lends its active script invocation.
    pub(super) fn InstallFragmentAnchor(
        &self,
        url: Option<&str>,
        should_scroll: bool,
        invocation: Option<&dyn interaction::script::ScriptInvocation>,
    ) -> bool {
        let Some(runtime) = self.CurrentDocument() else {
            return false;
        };
        let mut anchor = {
            let mut owner = runtime.document.borrow_mut();
            let doc = owner.GetDocumentMut();
            let url = url.unwrap_or_else(|| doc.DocumentURL());
            let fragment = url.split_once('#').map(|(_, fragment)| fragment);
            let svg =
                doc.DocumentType(doc.Root()) == dom::persistent_document::DOMDocumentType::kSVG;
            if fragment.is_none() && doc.CssTarget().is_none() && !svg {
                return false;
            }
            let target = fragment.and_then(|fragment| {
                let name = fragment
                    .split_once(":~:")
                    .map_or(fragment, |(name, _)| name);
                doc.FindFragmentAnchor(name)
            });
            doc.SetCSSTarget(target);
            let element = target.is_some_and(|index| index != doc.Root());
            let node = target.map(|index| doc.Node(index).Id());
            drop(owner);
            self.ScheduleVisualUpdate();
            let Some(node) = node else { return false };
            if !should_scroll || (svg && (self.state.Owner().is_some() || !element)) {
                return false;
            }
            ElementFragmentAnchor {
                node,
                needs_focus: element,
                needs_invoke: true,
            }
        };
        // Focus can synchronously navigate or force layout. Disarm the
        // previous anchor first and preserve one installed by a listener.
        let slot = &self.View().fragment_anchor;
        slot.take();
        if anchor.needs_focus
            && runtime
                .document
                .borrow()
                .GetDocument()
                .HaveRenderBlockingResourcesLoaded()
        {
            self.FocusFragment(&runtime, anchor.node, invocation);
            if !self.IsCurrentRuntime(&runtime) || slot.get().is_some() {
                return true;
            }
            anchor.needs_focus = false;
        }
        slot.set(Some(anchor));
        true
    }

    fn FocusFragment(
        &self,
        runtime: &DocumentEngines,
        node: u64,
        invocation: Option<&dyn interaction::script::ScriptInvocation>,
    ) {
        let Some(interaction) = runtime.Interaction() else {
            return;
        };
        let focus =
            |document: &interaction::mutation::InteractionDocument,
             script: Option<&dyn interaction::script::ScriptInvocation>| {
                if let Some(script) = script {
                    interaction
                        .WithScriptInvocation(script)
                        .ApplyFragmentAnchorFocus(document, node);
                } else {
                    interaction.ApplyFragmentAnchorFocus(document, node);
                }
            };
        if let Some(script) = invocation {
            focus(&runtime.document.Handle(), Some(script));
        } else {
            self.WithFrameTurn(|_, document, script| focus(document, script));
        }
    }

    pub(super) fn ApplyPendingFragmentFocus(&self) {
        let slot = &self.View().fragment_anchor;
        let Some(mut anchor) = slot.get().filter(|a| a.needs_focus) else {
            return;
        };
        let Some(doc) = self.CurrentDocument() else {
            return;
        };
        if !doc
            .document
            .borrow()
            .GetDocument()
            .HaveRenderBlockingResourcesLoaded()
        {
            return;
        }
        anchor.needs_focus = false;
        slot.set(anchor.needs_invoke.then_some(anchor));
        self.FocusFragment(&doc, anchor.node, None);
    }

    /// An explicit scroll takes precedence over subsequent layouts.
    pub(super) fn DidScrollFragmentAnchor(&self) {
        let slot = &self.View().fragment_anchor;
        if let Some(mut anchor) = slot.get() {
            anchor.needs_invoke = false;
            slot.set(anchor.needs_focus.then_some(anchor));
        }
    }

    pub(super) fn InvokeFragmentAnchor(&self) {
        let slot = &self.View().fragment_anchor;
        let Some(anchor) = slot.get().filter(|a| a.needs_invoke) else {
            return;
        };
        let Some(runtime) = self.CurrentDocument() else {
            return;
        };
        let target = {
            let owner = runtime.document.borrow();
            let doc = owner.GetDocument();
            if !doc.HaveRenderBlockingResourcesLoaded() {
                return;
            }
            doc.FindNodeById(anchor.node)
                .filter(|&idx| doc.IsConnectedToDocument(idx))
                .and_then(|idx| {
                    if idx == doc.Root() {
                        doc.DocumentElement()
                    } else {
                        Some(idx)
                    }
                })
                .map(|idx| doc.Node(idx).Id())
        };
        // ScrollIntoView itself can trigger DidScroll and nested layout.
        // Re-arm only while this document awaits load or pending focus.
        slot.take();
        let Some(target) = target else { return };
        self.ScrollFragmentAnchorAfterLayout(&runtime, target);
        if self.IsCurrentRuntime(&runtime)
            && slot.get().is_none()
            && (anchor.needs_focus || !runtime.document.borrow().GetDocument().IsLoadCompleted())
        {
            slot.set(Some(anchor));
        }
    }

    fn ScrollFragmentAnchorAfterLayout(&self, document: &DocumentEngines, target: u64) {
        use layout::mutation::{ScrollIntoView, ScrollUpdate};
        let Some(layout) = &document.layout else {
            return;
        };
        let mut result = None;
        layout.borrow_mut().UpdateScroll(ScrollUpdate::IntoView(
            target,
            ScrollIntoView::Anchor,
            &mut result,
        ));
        if let Some(result) = result {
            self.ApplyNativeScrollResult(document, result);
        }
    }
}
