//! Chromium's native `CompositingReasons` value domain as read by
//! PaintArtifactCompositor::GetCompositingReasons
//! (paint_artifact_compositor.cc:1629-1745).

/// The CompositingReason values PaintArtifactCompositor reports for a layer
/// (platform/graphics/compositing_reasons.h:20-102). Moved from the deleted
/// compositor_layerize crate.
#[derive(Clone, Copy)]
pub enum CompositingReason {
    OverflowScrolling,
    FixedAttachmentBackground,
    Caret,
    Scrollbar,
    Canvas,
    DevToolsOverlay,
    Plugin,
    Video,
    IFrame,
    LinkHighlight,
    Viewport,
    ViewTransitionContent,
    BackfaceVisibilityHidden,
    Overlap,
}

#[derive(Clone, Default, Debug)]
pub struct CompositingReasons {
    source: foundation::CompositingReasons,
}

impl CompositingReasons {
    pub fn from_source(reasons: &foundation::CompositingReasons) -> Self {
        Self { source: *reasons }
    }

    pub fn descriptions(&self) -> Vec<&'static str> {
        foundation::Descriptions(self.source)
    }

    pub fn short_names(&self) -> Vec<&'static str> {
        foundation::ShortNames(self.source)
    }

    pub fn empty(&self) -> bool {
        self.source.IsEmpty()
    }

    pub fn Put(&mut self, reason: CompositingReason) {
        let reason = match reason {
            CompositingReason::OverflowScrolling => {
                foundation::CompositingReason::kOverflowScrolling
            }
            CompositingReason::FixedAttachmentBackground => {
                foundation::CompositingReason::kFixedAttachmentBackground
            }
            CompositingReason::Caret => foundation::CompositingReason::kCaret,
            CompositingReason::Scrollbar => foundation::CompositingReason::kScrollbar,
            CompositingReason::Canvas => foundation::CompositingReason::kCanvas,
            CompositingReason::DevToolsOverlay => foundation::CompositingReason::kDevToolsOverlay,
            CompositingReason::Plugin => foundation::CompositingReason::kPlugin,
            CompositingReason::Video => foundation::CompositingReason::kVideo,
            CompositingReason::IFrame => foundation::CompositingReason::kIFrame,
            CompositingReason::LinkHighlight => foundation::CompositingReason::kLinkHighlight,
            CompositingReason::Viewport => foundation::CompositingReason::kViewport,
            CompositingReason::ViewTransitionContent => {
                foundation::CompositingReason::kViewTransitionContent
            }
            CompositingReason::BackfaceVisibilityHidden => {
                foundation::CompositingReason::kBackfaceVisibilityHidden
            }
            CompositingReason::Overlap => foundation::CompositingReason::kOverlap,
        };
        self.source.Put(reason);
    }

    pub fn PutAll(&mut self, other: Self) {
        self.source.PutAll(other.source);
    }
}
