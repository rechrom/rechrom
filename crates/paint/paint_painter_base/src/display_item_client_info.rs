#![allow(non_snake_case)]

//! The painted object as Blink's DisplayItemClient
//! (platform/graphics/paint/display_item_client.h): a LayoutObject, its
//! PaintLayer, its scrolling-background and selection clients. Their
//! identity and cache-validity facts live on Layout's resident fragment
//! sidecar; PaintController reads them through these views without copying.

use std::sync::Arc;

use layout::result::FragmentPaintData;
use paint_artifact::{DisplayItemClient, DisplayItemClientInfo, RasterEffectOutset};
use paint_input_types::layout_input::Offset;

use crate::paint_object::PaintObject;

/// DisplayItemClientInfo of the clients a fragment's paint sidecar carries.
pub trait FragmentDisplayItemClientInfo: Sized {
    fn from_fragment(fragment: &FragmentPaintData) -> Self;
    fn from_paint_layer(fragment: &FragmentPaintData) -> Option<Self>;
    fn from_scrolling_background(fragment: &FragmentPaintData) -> Option<Self>;
    fn from_selection(fragment: &FragmentPaintData) -> Option<Self>;
}

impl FragmentDisplayItemClientInfo for DisplayItemClientInfo {
    // Source: platform/graphics/paint/paint_controller.cc reads the live
    // DisplayItemClient; the payload resolves that same client.
    fn from_fragment(fragment: &FragmentPaintData) -> Self {
        let state = fragment.paint.DisplayItemClientState();
        Self {
            invalidation_reason: state.invalidation_reason,
            is_cacheable: state.is_cacheable,
            is_just_created: state.is_just_created,
        }
    }

    fn from_paint_layer(fragment: &FragmentPaintData) -> Option<Self> {
        (fragment.paint.PaintLayerClientId() != 0).then(|| {
            let state = fragment.paint.PaintLayerClientState();
            Self {
                invalidation_reason: state.invalidation_reason,
                is_cacheable: state.is_cacheable,
                is_just_created: state.is_just_created,
            }
        })
    }

    fn from_scrolling_background(fragment: &FragmentPaintData) -> Option<Self> {
        let scroll = fragment.ViewScrollContainer()?;
        (scroll.scrolling_background_client_id != 0).then(|| {
            let state = fragment.paint.ScrollClientState(
                scroll.scrolling_background_client_id,
                scroll.scrolling_background_client_invalidation_reason,
                scroll.scrolling_background_client_is_cacheable,
                scroll.scrolling_background_client_is_just_created.get(),
            );
            Self {
                invalidation_reason: state.invalidation_reason,
                is_cacheable: state.is_cacheable,
                is_just_created: state.is_just_created,
            }
        })
    }

    fn from_selection(fragment: &FragmentPaintData) -> Option<Self> {
        (fragment.paint.SelectionClientId() != 0).then(|| {
            let state = fragment.paint.SelectionClientState();
            Self {
                invalidation_reason: state.invalidation_reason,
                is_cacheable: state.is_cacheable,
                is_just_created: state.is_just_created,
            }
        })
    }
}

/// The painted occurrence's own drawing client: its LayoutObject's
/// DisplayItemClient, read from the fragment paint sidecar.
impl DisplayItemClient for PaintObject<'_, '_> {
    #[inline]
    fn ClientId(self) -> u64 {
        self.Fragment()
            .expect("PrePaint node must own a fragment")
            .paint
            .DisplayItemClientId()
    }

    #[inline]
    fn DisplayItemFragment(self) -> u32 {
        PaintObject::DisplayItemFragment(self)
    }

    #[inline]
    fn ClientInfo(self) -> DisplayItemClientInfo {
        DisplayItemClientInfo::from_fragment(
            self.Fragment().expect("PrePaint node must own a fragment"),
        )
    }

    #[inline]
    fn OwnerNodeId(self) -> i32 {
        self.Fragment()
            .expect("PrePaint node must own a fragment")
            .paint
            .DisplayItemClientOwnerNodeId()
    }

    fn DebugName(self) -> Arc<str> {
        self.Fragment()
            .expect("PrePaint node must own a fragment")
            .paint
            .DisplayItemClientDebugName()
    }

    #[inline]
    fn VisualRectOutsetForRasterEffects(self) -> RasterEffectOutset {
        self.Fragment()
            .expect("PrePaint node must own a fragment")
            .paint
            .DisplayItemRasterEffectOutset()
    }

    #[inline]
    fn HasSelfVisualOverflow(self) -> bool {
        let fragment = self.Fragment().expect("PrePaint node must own a fragment");
        // SelfInkOverflowRect() of the painted fragment or item, read live
        // from the cursor; a detached fixture keeps its stored rect.
        let has_self_ink_overflow = match self.SourceCursor() {
            Some(cursor) => cursor.SelfInkOverflowRect().is_some(),
            None => fragment.ViewSelfInkOverflow().is_some(),
        };
        has_self_ink_overflow || fragment.ViewBoxSelfVisualOverflow().is_some()
    }

    #[inline]
    fn PaintSnapOffset(self) -> Offset {
        self.paint_snap_offset()
    }

    #[inline]
    fn FragmentInstanceKey(self) -> usize {
        self.Fragment().expect("PrePaint node must own a fragment") as *const FragmentPaintData
            as usize
    }

    #[inline]
    fn FragmentInstanceId(self) -> u64 {
        self.Fragment()
            .expect("PrePaint node must own a fragment")
            .ViewFragmentInstanceId()
    }
}
