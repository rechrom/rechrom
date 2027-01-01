#![allow(non_snake_case)]

use foundation::UnsupportedLayout;
use layout_style::style::anonymous_style::CreateAnonymousStyleBuilderWithDisplay;
use layout_style::style::computed_style::{ComputedStyle, ComputedStyleBuilder};
use layout_style::style::computed_style_constants::PseudoId;
use style_values::EDisplay;

use super::super::layout_box_model_object::LayoutBoxModelObject;
use super::super::layout_object::{LayoutObject, OverflowRecalcType};

impl LayoutObject {
    // Chromium core/layout/layout_object_inl.h:14-51.
    #[inline(never)]
    pub fn MarkContainerChainForOverflowRecalcIfNeeded(
        &mut self,
        mark_container_chain_scrollable_overflow_recalc: bool,
    ) {
        self.CheckIsNotDestroyed();
        let mut object: *mut LayoutObject = self;
        loop {
            let current = unsafe { &mut *object };
            object = if current.IsTableCell() || current.IsTableRow() {
                current.Parent()
            } else {
                current.Container()
            };
            if object.is_null() {
                break;
            }
            let ancestor = unsafe { &mut *object };
            let already_marked = mark_container_chain_scrollable_overflow_recalc
                && ancestor.ChildNeedsScrollableOverflowRecalc();
            if mark_container_chain_scrollable_overflow_recalc && !already_marked {
                ancestor.SetChildNeedsScrollableOverflowRecalc();
            }
            // A local layout can stop below its painting layer. Only stop
            // this walk when both kinds of overflow have already propagated.
            if ancestor.HasLayer() {
                let model = unsafe { &*foundation::To::<LayoutBoxModelObject>(object) };
                if model.HasSelfPaintingLayer() {
                    let layer = unsafe { &mut *model.Layer() };
                    if !layer.NeedsVisualOverflowRecalc() {
                        layer.SetNeedsVisualOverflowRecalc();
                    } else if already_marked {
                        return;
                    }
                }
            }
        }
    }

    // cpp: layoutng/internal/layout_object.h:2879-2880
    pub fn SetNeedsOverflowRecalc(&mut self) {
        self.SetNeedsOverflowRecalcWithType(OverflowRecalcType::kLayoutAndVisualOverflowRecalc);
    }

    // Source: core/layout/layout_object_hot.cc:54-76.
    pub fn SetNeedsOverflowRecalcWithType(&mut self, overflow_recalc_type: OverflowRecalcType) {
        self.CheckIsNotDestroyed();
        let mark_container_chain_scrollable_overflow_recalc =
            !self.SelfNeedsScrollableOverflowRecalc();
        if overflow_recalc_type == OverflowRecalcType::kLayoutAndVisualOverflowRecalc {
            self.SetSelfNeedsScrollableOverflowRecalc();
        }
        debug_assert!(
            overflow_recalc_type == OverflowRecalcType::kOnlyVisualOverflowRecalc
                || overflow_recalc_type == OverflowRecalcType::kLayoutAndVisualOverflowRecalc
        );
        self.SetShouldCheckForPaintInvalidation();
        self.MarkSelfPaintingLayerForVisualOverflowRecalc();
        if mark_container_chain_scrollable_overflow_recalc {
            self.MarkContainerChainForOverflowRecalcIfNeeded(
                overflow_recalc_type == OverflowRecalcType::kLayoutAndVisualOverflowRecalc,
            );
        }
    }

    // Creation, style propagation and font binding must all ask the same
    // object engine how to adjust an anonymous text-combine wrapper.
    pub(crate) fn AnonymousStyleBuilder(
        &mut self,
        parent_style: &ComputedStyle,
        display: EDisplay,
    ) -> ComputedStyleBuilder {
        let mut builder = CreateAnonymousStyleBuilderWithDisplay(
            parent_style,
            display,
            parent_style.AppliedTextDecorationData(),
        );
        if self.IsLayoutTextCombine() {
            let Some(inline) = unsafe { self.FactorySet().as_ref() }.and_then(|f| f.inline.as_deref()) else {
                std::panic::panic_any(UnsupportedLayout::new(
                    "inline layout module is not installed",
                ));
            };
            inline.UpdateAnonymousTextCombineStyle(self, &mut builder);
        }
        builder
    }

    // cpp: layoutng/internal/layout_object_hot.cc:69-128
    #[inline(never)]
    pub fn PropagateStyleToAnonymousChildren(&mut self) {
        self.CheckIsNotDestroyed();
        let mut child = self.SlowFirstChild();
        while !child.is_null() {
            let child_ref = unsafe { &mut *child };
            if !child_ref.IsAnonymous()
                || child_ref.StyleRef().StyleType() != PseudoId::kPseudoIdNone
                || child_ref.AnonymousHasStylePropagationOverride()
            {
                child = child_ref.NextSibling();
                continue;
            }

            let display = child_ref.StyleRef().Display();
            let mut new_style_builder = child_ref.AnonymousStyleBuilder(self.StyleRef(), display);
            self.UpdateAnonymousChildStyle(child, &mut new_style_builder);
            child_ref.SetStyle(new_style_builder.TakeStyle());
            child = child_ref.NextSibling();
        }

        let pseudo_id = self.StyleRef().StyleType();
        if pseudo_id == PseudoId::kPseudoIdNone {
            return;
        }
        if pseudo_id == PseudoId::kPseudoIdMarker && self.StyleRef().ContentBehavesAsNormal() {
            return;
        }
        let mut child = self.NextInPreOrder(self);
        while !child.is_null() {
            let child_ref = unsafe { &mut *child };
            if !child_ref.IsAnonymous() {
                child = child_ref.NextInPreOrderAfterChildren(self);
                continue;
            }
            if child_ref.IsText() || child_ref.IsQuote() || child_ref.IsImage() {
                child_ref.SetPseudoElementStyle(self);
            }
            child = child_ref.NextInPreOrder(self);
        }
    }
}
