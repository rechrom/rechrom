use layout_base::fragment_tree::PaintResources;
use layout_base::internal::layout_input::BaseBackgroundFacts;
use layout_base::internal::layout_object::LayoutObject;
use layout_base::layout_engine::{ILayoutPublicationEngine, LayoutPublication};

pub struct LayoutPublicationEngine;

impl ILayoutPublicationEngine for LayoutPublicationEngine {
    fn BuildResources(&self, input: LayoutPublication<'_>) -> PaintResources {
        // Isolated SVG image documents paint into an image record whose canvas is
        // transparent. They must not inherit the ordinary page FrameView's opaque
        // white base backdrop; the outer page supplies whatever is behind the
        // image when the record is replayed.
        let is_document_image = input.IsDocumentImage();
        // LocalFrameView::BaseBackgroundColor: the embedder's facts, or the
        // opaque white default (transparent for an isolated image document).
        let base_background = match input.BaseBackground() {
            Some(facts) if !is_document_image => facts,
            _ => BaseBackgroundFacts {
                color: foundation::PaintColor {
                    red: 1.0,
                    green: 1.0,
                    blue: 1.0,
                    alpha: if is_document_image { 0.0 } else { 1.0 },
                },
                paints_opaque: !is_document_image,
                clear: !is_document_image,
            },
        };
        input.ResourcesWithBackground(base_background)
    }

    fn UpdateDescendantDependentFlags(&self, root: &LayoutObject) {
        let enclosing_layer = root.EnclosingLayer();
        if !enclosing_layer.is_null() {
            let root_layer = unsafe { &*enclosing_layer }.Root();
            if !root_layer.is_null() {
                unsafe { &mut *root_layer }.UpdateDescendantDependentFlags();
            }
        }
    }
}
