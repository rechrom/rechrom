// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Uncached custom scrollbar parts and scroll corners on the live source element.
use super::*;
use super::uncached::UncachedStyle;

impl DocumentStyleEngine {
    /// cpp: CustomScrollbar::UpdateScrollbarPart -> GetScrollbarPseudoElementStyle
    /// (custom_scrollbar.cc:137-165, 240-246): the uncached style of one
    /// `part` of a custom scrollbar whose style source is the node
    /// `source_node_id` (LayoutObject::GetUncachedPseudoElementStyle with
    /// StyleRequest(PseudoForScrollbarPart(part), scrollbar, part,
    /// &source_style)). `scrollbar` carries the live Scrollbar facts the
    /// scrollbar pseudo-classes match; :window-inactive reads the page
    /// activity `IStyleEnvironment::PageFocus` stored. Like
    /// `EnsureElementStyle`, a synchronous request made after style recalc. None
    /// when no rule styles the part or the node has no element style.
    pub(super) fn ResolveScrollbarPart(
        &mut self,
        document: &mut StyleDocument,
        source_node_id: u64,
        part: foundation::scrollbar_part::ScrollbarPart,
        scrollbar: foundation::scrollbar_part::ScrollbarPartStyleState,
    ) -> Result<Option<Persistent<ComputedStyle>>, DocumentStyleError> {
        use crate::scrollbar_style::{ScrollbarStylePart, ScrollbarStyleState};
        let to_style_part = |part: foundation::scrollbar_part::ScrollbarPart| {
            ScrollbarStylePart::try_from(part as u32).unwrap_or(ScrollbarStylePart::kNoPart)
        };
        let style_part = to_style_part(part);
        let Some(pseudo_id) = style_part.PseudoId() else {
            return Ok(None);
        };
        let Some(source) = document.FindNodeById(source_node_id) else {
            return Ok(None);
        };
        let state = ScrollbarStyleState {
            page_active: self.selectors.borrow().page_is_active,
            enabled: scrollbar.enabled,
            horizontal: scrollbar.horizontal,
            hovered_part: to_style_part(scrollbar.hovered_part),
            pressed_part: to_style_part(scrollbar.pressed_part),
            native_theme_has_buttons: scrollbar.native_theme_has_buttons,
            scroll_corner_visible: scrollbar.scroll_corner_visible,
        };
        let media = self.media_values.clone();
        self.ResolveUncachedScrollbarStyle(
            document,
            &media,
            source,
            pseudo_id,
            style_part,
            Some(state),
        )
    }

    /// cpp: PaintLayerScrollableArea::UpdateScrollCornerStyle
    /// (paint_layer_scrollable_area.cc): the uncached ::-webkit-scrollbar-corner
    /// style of the style source `source_node_id`, StyleRequest(
    /// kPseudoIdScrollbarCorner, &source_style) without a scrollbar. Only
    /// :window-inactive applies, from the stored page activity.
    pub(crate) fn ResolveScrollCorner(
        &mut self,
        document: &mut StyleDocument,
        source_node_id: u64,
    ) -> Result<Option<Persistent<ComputedStyle>>, DocumentStyleError> {
        let Some(source) = document.FindNodeById(source_node_id) else {
            return Ok(None);
        };
        let media = self.media_values.clone();
        self.ResolveUncachedScrollbarStyle(
            document,
            &media,
            source,
            PseudoId::kPseudoIdScrollbarCorner,
            crate::scrollbar_style::ScrollbarStylePart::kNoPart,
            None,
        )
    }

    /// cpp: CustomScrollbar::GetScrollbarPseudoElementStyle
    /// (custom_scrollbar.cc:137-165) -> LayoutObject::
    /// GetUncachedPseudoElementStyle (layout_object.cc) -> Element::
    /// UncachedStyleForPseudoElement -> StyleResolver::StyleForPseudoElement
    /// with StyleRequest(pseudo_id, scrollbar, part, &source_style)
    /// (style_request.h). PaintLayerScrollableArea::UpdateScrollCornerStyle
    /// asks the same way for kPseudoIdScrollbarCorner without a scrollbar.
    ///
    /// Resolves one scrollbar part through the document's current RuleSets
    /// and StyleResolver, inheriting from the live source element's
    /// ComputedStyle. The result is uncached: it neither reads nor fills the
    /// element's pseudo-element style cache, and the caller hands it to the
    /// same scrollbar part. Runs after the style lifecycle (Document is
    /// style-clean), as Blink's call from LayoutBox::StyleDidChange /
    /// PaintLayerScrollableArea does inside the lifecycle.
    fn ResolveUncachedScrollbarStyle(
        &mut self,
        document_owner: &mut StyleDocument,
        media: &MediaValuesCachedData,
        source_node: usize,
        pseudo_id: PseudoId,
        part: crate::scrollbar_style::ScrollbarStylePart,
        scrollbar: Option<crate::scrollbar_style::ScrollbarStyleState>,
    ) -> Result<Option<Persistent<ComputedStyle>>, DocumentStyleError> {
        let mut trace =
            browser_tracing::span("style_resolve", "StyleEngine.ResolveScrollbarPartStyle");
        trace.set("pseudo", pseudo_id.value() as f64);
        self.EnsureAttached()?;
        if document_owner.Query(document_owner.Root()).DocumentInfo().handle != self.document {
            return Err(DocumentStyleError::WrongDocument);
        }
        // LayoutObject::GetUncachedPseudoElementStyle asks the first Element
        // ancestor-or-self of the style source's node.
        let mut element = (source_node < document_owner.Query(document_owner.Root()).DocumentInfo().node_count).then_some(source_node);
        while let Some(index) = element {
            if document_owner.Query(index).node.Type() == DOMNodeType::kElement {
                break;
            }
            element = document_owner.Traverse(index, StyleRelation::Parent).First();
        }
        let Some(element) = element else {
            return Ok(None);
        };
        // The originating style is the live element's own owner, the one its
        // LayoutObject shares (layout_object->StyleRef()).
        let Some(source_style) = document_owner
            .Query(element).style
            .map(|style| style.computed_style_owner.clone())
        else {
            return Ok(None);
        };
        let Some(style) = self.ResolveUncachedStyle(
            document_owner, media, element, element, source_style,
            UncachedStyle::Scrollbar { pseudo_id, part, scrollbar },
        )? else {
            trace.set("resolved", 0.0);
            return Ok(None);
        };
        // custom_scrollbar.cc:159-163.
        if scrollbar.is_some() && unsafe { &*style.Get() }.DependsOnFontMetrics() {
            document_owner.Query(element).RecordScrollbarFontDependency();
        }
        trace.set("resolved", 1.0);
        Ok(Some(style))
    }
}
