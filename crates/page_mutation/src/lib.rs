#![allow(non_snake_case, non_camel_case_types)]
use cssom::CSSStyleSheet;
use dom::dom_mutation::DOMMutation;
use layout::input::{Offset, Size};

// cpp: page_mutation/page_mutation.h:45-47
pub use dom::InteractionStateMutation;
// cpp: page_mutation/page_mutation.h:49-52
#[derive(Clone, Default)]
pub struct CSSOMMutation {
    pub style_sheet: CSSStyleSheet,
    pub base_url: String,
}
// cpp: page_mutation/page_mutation.h:54-56
#[derive(Clone, Default)]
pub struct ViewportMutation {
    pub size: Size,
}
// cpp: page_mutation/page_mutation.h:58-61
#[derive(Clone, Default)]
pub struct ScrollMutation {
    pub target_node_id: u64,
    pub offset: Offset,
    /// Source: mojom::blink::ScrollType. This survives Page coalescing so the
    /// resident ScrollableArea can distinguish explicit scrolls from layout
    /// side effects and notify the macOS painted-scrollbar animator.
    pub scroll_type: layout_style::style::scroll_enums::mojom::blink::ScrollType,
}
pub use animation::{AnimationCascadeOrigin, AnimationStyleSample, AnimationTick};
// cpp: page_mutation/page_mutation.h:76-82
#[derive(Clone)]
pub enum PageMutation {
    DOMMutation(DOMMutation),
    InteractionStateMutation(InteractionStateMutation),
    CSSOMMutation(CSSOMMutation),
    ViewportMutation(ViewportMutation),
    ScrollMutation(ScrollMutation),
    AnimationTick(AnimationTick),
}
