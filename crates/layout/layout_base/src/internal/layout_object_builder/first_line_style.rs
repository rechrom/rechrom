// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Parent overrides for the first formatted line in the attached layout tree.
use super::*;
use crate::internal::layout_block_flow::LayoutBlockFlow;
use crate::internal::layout_object::InheritedFirstLineStyle;
use foundation::Member;
use layout_style::style::{
    computed_style::FirstLineStyleRequest, computed_style_base::ComputedStyleBase,
    computed_style_constants::PseudoId,
};

type Resolve<'a> =
    dyn FnMut(FirstLineStyleRequest<'_>) -> Option<Persistent<StyleComputedStyle>> + 'a;

impl LayoutObjectTree {
    pub(crate) fn MayHaveFirstLineStyles(&self) -> bool {
        unsafe { &*self.storage_ }.may_have_first_line_styles
    }

    // LayoutObject::FirstLineStyleWithoutFallback (layout_object.cc:4458-4551).
    // The receiving block and each inline need their own cascade. Resolve
    // parent before child, after attachment and before binding platform fonts.
    pub(crate) fn ResolveFirstLineStyles(&mut self, resolve: &mut Resolve<'_>) -> bool {
        let root = self.RootMut() as *mut LayoutObject;
        let mut current = root;
        let mut has_direct = false;
        let mut changed = false;
        while let Some(object) = unsafe { current.as_mut() } {
            if object.Attachment().is_some()
                && !object.IsAnonymous()
                && (object.IsLayoutBlockFlow() || object.IsLayoutInline())
            {
                if object.BehavesLikeBlockContainer()
                    && object
                        .StyleRef()
                        .HasPseudoElementStyle(PseudoId::kPseudoIdFirstLine)
                    && !object.AttachedFirstLineStyle().is_null()
                {
                    has_direct = true;
                    object.AttachmentMut().inherited_first_line = None;
                } else {
                    changed |= UpdateFirstLine(object, resolve);
                }
            }
            current = object.NextInPreOrder(root);
        }
        unsafe { &mut *self.storage_ }.may_have_first_line_styles = has_direct;
        changed
    }
}

// Use the cascade result, not the font-bound clone which PrepareTree can
// replace after a font load. The original style owns the direct pseudo cache.
fn LineStyle(object: &LayoutObject) -> Option<&StyleComputedStyle> {
    let attachment = object.Attachment()?;
    if let Some(line) = &attachment.inherited_first_line {
        return unsafe { line.style.Get().as_ref() };
    }
    if attachment.first_line_style.Get().is_null() {
        return None;
    }
    let node = object.GetNode()?;
    let owner = node.GetDocument().ResolvedStyleFor(node.Index())?;
    unsafe { &*owner.computed_style_owner.Get() }.CachedFirstLineStyleForLayout()
}

fn RequestFor(object: &LayoutObject) -> Option<(&StyleComputedStyle, FirstLineStyleRequest<'_>)> {
    if object.BehavesLikeBlockContainer() {
        // layout_object.cc:4497-4521, layout_block.cc:453-482. Walk only the
        // first in-flow chain. Never reuse an ancestor's computed values.
        let flow = DynamicTo::<LayoutBlockFlow>(std::ptr::from_ref(object).cast_mut());
        let mut parent = unsafe { &*flow }.FirstLineStyleParentBlock();
        while let Some(block) = unsafe { parent.as_ref() } {
            if block
                .StyleRef()
                .HasPseudoElementStyle(PseudoId::kPseudoIdFirstLine)
            {
                return Some((
                    LineStyle(block)?,
                    FirstLineStyleRequest::Block {
                        ancestor: block.GetNode()?.Index(),
                        block: object.GetNode()?.Index(),
                    },
                ));
            }
            // The parent was resolved earlier in preorder. An ordinary
            // block without a variant ends this chain.
            if !block.IsAnonymous() && block.AttachedFirstLineStyle().is_null() {
                break;
            }
            parent = block.FirstLineStyleParentBlock();
        }
    } else if object.IsLayoutInline()
        && !matches!(
            object.StyleRef().StyleType(),
            PseudoId::kPseudoIdFirstLetter | PseudoId::kPseudoIdMarker
        )
    {
        // layout_object.cc:4522-4548. An inline inherits from the parent's
        // first-line style but its own declarations still win.
        let parent = unsafe { object.Parent().as_ref() }?;
        let parent_style = LineStyle(parent)?;
        return Some((
            parent_style,
            FirstLineStyleRequest::Inherited {
                element: object.GetNode()?.Index(),
                parent: parent.GetNode()?.Index(),
                parent_style,
            },
        ));
    }
    None
}

fn UpdateFirstLine(object: &mut LayoutObject, resolve: &mut Resolve<'_>) -> bool {
    let old = object.Attachment().unwrap().inherited_first_line.as_deref();
    let next = match RequestFor(object) {
        Some((source, request)) => {
            // A replacement of this object's own style has cleared its
            // attached variant. Retain a cached result only when both
            // the receiver and the parent override are unchanged.
            if !object.AttachedFirstLineStyle().is_null()
                && old.is_some_and(|line| std::ptr::eq(line.source.Get(), source))
            {
                return false;
            }
            resolve(request).map(|style| {
                Box::new(InheritedFirstLineStyle {
                    source: Member::from_ptr(std::ptr::from_ref(source).cast_mut()),
                    style: Member::from_ptr(style.Get()),
                })
            })
        }
        None => None,
    };
    // LayoutObject::SetStyle and ApplyFirstLineChanges (layout_object.cc:
    // 3021-3029,3511-3556). A first-line font change needs fresh inline
    // items; a color-only change invalidates the painted first line.
    let before = old.map(|line| unsafe { &*line.style.Get() });
    let after = next.as_ref().map(|line| unsafe { &*line.style.Get() });
    let (layout, paint) = match (before, after) {
        (None, None) => return false,
        (Some(a), Some(b)) => {
            let fields = ComputedStyleBase::FieldInvalidationDiff(a, b);
            (a.VisualInvalidationDiffNeedsLayout(b, fields), fields != 0)
        }
        _ => (true, true),
    };
    // ComputedStyle::ComputeDifference (computed_style.cc:415-432) reads
    // this cache from the canonical owner before the next attachment.
    if object.IsLayoutInline() {
        if let Some(node) = object.GetNode() {
            if let Some(owner) = node.GetDocument().ResolvedStyleFor(node.Index()) {
                unsafe { &*owner.computed_style_owner.Get() }
                    .SetCachedInheritedFirstLineStyle(after);
            }
        }
    }
    let bound = unsafe { object.AttachedFirstLineStyle().as_ref() };
    let retained = match (before, after, bound) {
        (Some(a), Some(b), Some(prev)) if FontRequestInputsEqual(a, b) => {
            Some(PreservePaintOnlyFontBinding(b, prev))
        }
        _ => None,
    };
    let style = retained
        .or_else(|| after.map(std::ptr::from_ref))
        .unwrap_or(std::ptr::null());
    let attachment = object.AttachmentMut();
    attachment.first_line_style = Member::from_ptr(style.cast_mut());
    attachment.first_line_style_resources = None;
    attachment.inherited_first_line = next;
    if !style.is_null() && retained.is_none() {
        attachment.font_binding_clean = false;
    }
    if layout {
        object.SetNeedsCollectInlines();
        object.SetNeedsLayoutAndIntrinsicWidthsRecalcAndFullPaintInvalidation(
            &raw const crate::internal::layout_invalidation_reason::kStyleChange,
        );
    } else if paint {
        object.SetShouldDoFullPaintInvalidation();
        if let Some(block) = unsafe { object.InclusiveContainingBlock().as_mut() } {
            if let Some(container) = unsafe { block.NearestInnerBlockWithFirstLine().as_mut() } {
                container.SetShouldDoFullPaintInvalidationForFirstLine();
            }
        }
    }
    layout || paint
}
