//! Layout facts for editing, text iteration and composition markers.
use super::*;
use dom::persistent_document::DOMShadowRootMode;
use dom::DOMAutofillState;
use crate::core::editing::markers::document_marker_controller::{DocumentMarkerController, MarkerEffect};
use crate::core::editing::{
    position_units_paragraph::{ParagraphLayoutFacts, ParagraphTextFacts},
};
use crate::core::editing::{
    plain_text_range::PlainTextRange,
    iterators::{
        text_iterator::{
            TextIteratorLayoutFacts, TextIteratorTextRun,
        },
        text_iterator_behavior::TextIteratorBehavior,
    },
};
use layout::values::DocumentCompositionMarker;
use std::rc::Rc;

// ParagraphContext
impl EditingPositionContext<'_> {
    pub fn ParagraphLayout(&self, node: &u64) -> Option<ParagraphLayoutFacts> {
        let facts = self.Layout(node)?.EditingParagraphLayoutFacts();
        Some(ParagraphLayoutFacts {
            visible: facts.visible,
            br: facts.br,
            selectable: facts.selectable,
            user_select_all: facts.user_select_all,
            text: facts.text.map(|text| ParagraphTextFacts {
                transformed_text: text.transformed_text,
                preserve_breaks: text.preserve_breaks,
                resolved_text_length: text.resolved_text_length,
                caret_max_offset: text.caret_max_offset,
                text_start_offset: text.text_start_offset,
            }),
        })
    }
    pub fn IsRenderedAsNonInlineTableImageOrHR(&self, node: &u64) -> bool {
        self.Layout(node).is_some_and(|node| {
            node.EditingParagraphLayoutFacts()
                .is_rendered_as_non_inline_table_image_or_hr
        })
    }
    pub fn IsDOMDescendantOf(&self, node: &u64, ancestor: Option<&u64>) -> bool {
        ancestor.is_some_and(|ancestor| self.Dom().IsDescendant(node, ancestor))
    }
}

/// Opaque Interaction-owned source marker controller. The host only routes a
/// typed operation; it cannot inspect or mutate marker storage.
#[derive(Clone)]
pub struct CompositionMarkerOwner(Rc<DocumentMarkerController<u64>>);
impl CompositionMarkerOwner {
    pub fn SourceController(&self) -> &DocumentMarkerController<u64> {
        &self.0
    }
    pub fn new(document: u128) -> Self {
        Self(Rc::new(DocumentMarkerController::new(document)))
    }
    pub fn MoveMarkers(
        &self,
        from: u64,
        length: usize,
        to: u64,
    ) -> (Rc<[DocumentCompositionMarker]>, Vec<u64>) {
        let effects = self.0.MoveMarkers(&from, length, &to);
        (
            self.0.CompositionMarkersForPaint(),
            effects
                .into_iter()
                .filter_map(|effect| match effect {
                    MarkerEffect::InvalidatePaint(node) => Some(node),
                    _ => None,
                })
                .collect(),
        )
    }
}
// ImeTextSpanContext
impl EditingPositionContext<'_> {
    pub fn FlatContext(&self) -> Self {
        Self {
            document: self.document,
            layout: self.layout,
            flat: true,
            ui_locale: self.ui_locale,
            behavior: self.behavior,
        }
    }
    pub fn ToFlatTreePosition(&self, flat: &Self, position: &Position<u64>) -> Position<u64> {
        position_conversion::ToPositionInFlatTree(self, flat, position)
    }
    pub fn ImeSpanRange(
        &self,
        root: &u64,
        start: usize,
        end: usize,
    ) -> Option<(Position<u64>, Position<u64>)> {
        let range = RangeForOffsets(
            self,
            *root,
            PlainTextRange {
                start: start.try_into().ok()?,
                end: end.try_into().ok()?,
            },
        )?;
        Some(RangePositions(range))
    }
    pub fn SpellCheckingEnabledAt(&self, position: &Position<u64>) -> bool {
        position
            .ComputeContainerNode(self)
            .and_then(|node| self.Index(&node))
            .is_some_and(|index| {
                self.document
                    .IsSpellCheckingEnabledForElement(index, Some(true))
            })
    }
}

// EndOfLineContext
impl EditingPositionContext<'_> {
    pub fn NativeEndOfLine(&self, position: &PositionWithAffinity<u64>) -> PositionWithAffinity<u64> {
        self.NativeCaretPosition(position)
            .and_then(|native| {
                self.Layout(&native.position.node_id?)?
                    .EndOfLine(&native, Default::default())
            })
            .map(|native| self.SourceCaretPosition(native))
            .unwrap_or_default()
    }
}
// CommandPositionContext
impl EditingPositionContext<'_> {
    pub fn AbsoluteCaretBoundsOf(&self, position: &PositionWithAffinity<u64>) -> gfx::Rect {
        let Some(native) = NativePosition(&position.position, position.affinity) else {
            return Default::default();
        };
        let Some(node) = position
            .position
            .AnchorNode()
            .and_then(|node| self.Layout(node))
        else {
            return Default::default();
        };
        let (quad, empty) = node.CaretQuadAndEmpty(
            &native,
            Default::default(),
            position
                .position
                .ComputeEditingOffset(self)
                .min(i32::MAX as usize) as i32,
            node.CaretBarWidth(),
        );
        if empty {
            Default::default()
        } else {
            gfx::ToEnclosingRect(quad.BoundingBox())
        }
    }
    pub fn IsHorizontalWritingMode(&self, node: &u64) -> bool {
        self.Layout(node).is_some_and(|node| {
            node.EditingCaretFacts().writing_mode == foundation::WritingMode::kHorizontalTb
        })
    }
    pub fn IsHTMLBR(&self, node: &u64) -> bool {
        self.Index(node)
            .is_some_and(|index| self.document.Node(index).IsHTMLElement("br"))
    }
    pub fn IsLayoutText(&self, node: &u64) -> bool {
        self.Layout(node)
            .is_some_and(|node| node.EditingCaretFacts().is_text)
    }
    pub fn ShouldCollapseBreaks(&self, node: &u64) -> bool {
        self.Layout(node)
            .is_some_and(|node| node.EditingParagraphLayoutFacts().collapse_breaks)
    }
    pub fn TextCodeUnit(&self, node: &u64, offset: usize) -> Option<u16> {
        let index = self.Index(node)?;
        PositionTree::IsText(self, node)
            .then(|| self.document.CharacterDataUTF16(index).get(offset).copied())
            .flatten()
    }
    pub fn EditingUseDomPositionApiEnabled(&self) -> bool {
        false
    }
    pub fn IsBeforeNonCollapsedContent(&self, position: &Position<u64>) -> bool {
        position
            .AnchorNode()
            .and_then(|node| self.Layout(node))
            .and_then(|node| {
                node.EditingTextFacts(position.ComputeOffsetInContainerNode(self), false)
            })
            .is_some_and(|facts| facts.is_before_non_collapsed_character)
    }
    pub fn CaretQuad(&self, position: &Position<u64>) -> Option<(gfx::QuadF, bool)> {
        let native = NativePosition(position, TextAffinity::Downstream)?;
        let node = self.Layout(position.AnchorNode()?)?;
        Some(node.CaretQuadAndEmpty(
            &native,
            Default::default(),
            position.ComputeEditingOffset(self).min(i32::MAX as usize) as i32,
            node.CaretBarWidth(),
        ))
    }
    pub fn IsLayoutBlockFlow(&self, node: &u64) -> bool {
        self.Layout(node)
            .is_some_and(|node| node.EditingIsBlockFlow())
    }
}
// TextIteratorContext
impl<'a> EditingPositionContext<'a> {
    pub fn VisibleContext(&self) -> &Self {
        self
    }
    pub fn AssertTextIteratorLifecyclePrepared(&self) {
        assert!(self.layout.unwrap().FragmentRoot().is_some());
    }
    pub fn IsFlatTreeStrategy(&self) -> bool {
        self.flat
    }
    pub fn OpenShadowRoot(&self, node: &u64) -> Option<u64> {
        let root = self.document.ShadowRoot(self.Index(node)?)?;
        (self.document.ShadowRootMode(root) == Some(DOMShadowRootMode::kOpen))
            .then(|| self.document.Node(root).Id())
    }
    pub fn UserAgentShadowRoot(&self, node: &u64) -> Option<u64> {
        let root = self.document.ShadowRoot(self.Index(node)?)?;
        (self.document.ShadowRootMode(root) == Some(DOMShadowRootMode::kUserAgent))
            .then(|| self.document.Node(root).Id())
    }
    pub fn IsOpenShadowRoot(&self, node: &u64) -> bool {
        self.Index(node)
            .is_some_and(|i| self.document.ShadowRootMode(i) == Some(DOMShadowRootMode::kOpen))
    }
    pub fn TextTreeScopeRoot(&self, node: &u64) -> u64 {
        PositionTreeScope::TreeScopeRoot(self, node)
    }
    pub fn IsAtomicInline(&self, node: &u64) -> bool {
        self.Layout(node).is_some_and(|n| n.EditingIsAtomicInline())
    }
    pub fn CountShadowTreeUse(&self, _selection_to_string: bool, _window_find: bool) {}
    pub fn LayoutFacts(&self, node: &u64) -> Option<TextIteratorLayoutFacts> {
        let facts = self.Layout(node)?.EditingTextIteratorObjectFacts();
        Some(TextIteratorLayoutFacts {
            visible: facts.visible,
            selectable: facts.selectable,
            is_text: facts.is_text,
            is_box: facts.is_box,
            is_scroll_container: facts.is_scroll_container,
            is_layout_view: facts.is_layout_view,
            size_empty: facts.size_empty,
            out_of_flow: facts.out_of_flow,
            image: facts.image,
            embedded: facts.embedded,
            text_control: facts.text_control,
            br: facts.br,
            hr: facts.hr,
            table: facts.table,
            table_cell: facts.table_cell,
            table_row: facts.table_row,
            inline: facts.inline,
            block: facts.block,
            block_flow: facts.block_flow,
            floating_or_out_of_flow: facts.floating_or_out_of_flow,
            body: facts.body,
            has_height: facts.has_height,
            table_exists: facts.table_exists,
            table_first_cell: facts.table_first_cell,
            table_inline: facts.table_inline,
        })
    }
    pub fn IsHTMLElement(&self, node: &u64, tag: &str) -> bool {
        self.Index(node)
            .is_some_and(|i| self.document.Node(i).IsHTMLElement(tag))
    }
    pub fn HasDisplayContents(&self, node: &u64) -> bool {
        self.Index(node)
            .and_then(|i| self.document.ResolvedStyleFor(i))
            .and_then(|style| style.ComputedStyle())
            .is_some_and(|style| style.Display() == style_values::EDisplay::kContents)
    }
    pub fn LockedInclusiveAncestorPreventingLayout(&self, node: &u64) -> bool {
        let Some(mut index) = self.Index(node) else {
            return false;
        };
        loop {
            if self
                .document
                .DisplayLockContentState(index)
                .is_some_and(|state| state.is_locked && !state.should_layout_children)
            {
                return true;
            }
            let Some(parent) = self.document.FlatTreeParent(index) else {
                return false;
            };
            index = parent;
        }
    }
    pub fn DisplayLockAllowsSelectionTraversal(&self, node: &u64) -> bool {
        self.Index(node)
            .and_then(|i| self.document.DisplayLockContentState(i))
            .is_none_or(|state| !state.is_locked || state.should_layout_children)
    }
    pub fn IsFormControl(&self, node: &u64) -> bool {
        self.Index(node)
            .is_some_and(|i| self.document.FormControlClass(i).is_some())
    }
    pub fn EnclosingAutofilledOrPreviewedTextControl(&self, node: &u64) -> bool {
        text_offset_mapping::EnclosingTextControl(self, &Position::new(*node, 0))
            .and_then(|n| self.Index(&n))
            .is_some_and(|i| self.document.AutofillState(i) != DOMAutofillState::kNotFilled)
    }
    pub fn AltText(&self, node: &u64) -> foundation::String {
        self.Index(node)
            .and_then(|i| self.document.Node(i).FindAttribute("alt"))
            .map_or_else(foundation::String::default, |a| {
                foundation::String::FromUtf8(a.value.as_bytes())
            })
    }
    pub fn IsImageInput(&self, node: &u64) -> bool {
        self.Index(node)
            .is_some_and(|i| self.document.InputType(i) == Some(dom::DOMInputType::kImage))
    }
    pub fn CreateTextCursor(
        &self,
        node: &u64,
        start: usize,
        end: usize,
        behavior: TextIteratorBehavior,
    ) -> Option<layout::result::EditingTextRunCursor<'a>> {
        self.Layout(node)?.EditingTextRuns(
            start.try_into().ok()?,
            end.min(u32::MAX as usize) as u32,
            layout::values::EditingTextIteratorBehavior {
                ignores_style_visibility: behavior.IgnoresStyleVisibility(),
                ignores_css_text_transforms: behavior.IgnoresCssTextTransforms(),
                emits_original_text: behavior.EmitsOriginalText(),
                emits_space_for_nbsp: behavior.EmitsSpaceForNbsp(),
            },
        )
    }
    pub fn NextTextRun(&self, cursor: &mut layout::result::EditingTextRunCursor<'a>) -> Option<TextIteratorTextRun> {
        let run = cursor.next()?;
        Some(TextIteratorTextRun {
            dom_start: run.dom_start as usize,
            dom_end: run.dom_end as usize,
            text: run.text,
            text_start: run.text_start as usize,
            text_end: run.text_end as usize,
            is_text_security: run.is_text_security,
        })
    }
}
