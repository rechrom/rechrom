// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/dom/element_rare_data_vector.h
// and element.cc (SetRegionCaptureCropId, Set/ClearTrackedElementSubRect).
use super::{invalid_argument, DOMNode, DOMNodeType, PersistentDocument};
use paint_input_types::layout_input::TrackedElementSubRect;

/// Owned by the element, independent of the lifetime of its layout object.
/// Neither a paint read nor a missing-feature removal allocates this record.
#[derive(Clone, Default)]
pub(super) struct ElementTrackingData {
    crop_id: Option<[u64; 2]>,
    // Blink's flat_map, ordered by feature.
    rects: Vec<TrackedElementSubRect>,
}

impl DOMNode {
    fn EnsureTrackingData(&mut self) -> &mut ElementTrackingData {
        self.tracking.get_or_insert_with(Default::default)
    }

    pub fn RegionCaptureCropId(&self) -> Option<[u64; 2]> {
        self.tracking.as_ref()?.crop_id
    }

    pub fn TrackedElementSubRects(&self) -> &[TrackedElementSubRect] {
        self.tracking.as_ref().map_or(&[], |data| &data.rects)
    }
}

impl PersistentDocument {
    /// Source: Element::SetRegionCaptureCropId/GetRegionCaptureCropId.
    /// The token is installed at most once and causes a full paint update so
    /// the capture ID crosses the immutable Layout/Paint boundary.
    pub fn SetRegionCaptureCropId(&mut self, node_id: u64, crop_id: [u64; 2]) -> bool {
        if crop_id == [0; 2] {
            invalid_argument("region capture crop id must be non-null");
        }
        let node = self
            .FindNodeById(node_id)
            .unwrap_or_else(|| invalid_argument("region capture element is missing"));
        if self.arena[node].Type() != DOMNodeType::kElement {
            invalid_argument("region capture target must be an element");
        }
        if self.arena[node].RegionCaptureCropId().is_some() {
            invalid_argument("region capture crop id is already installed");
        }
        self.arena[node].EnsureTrackingData().crop_id = Some(crop_id);
        // Element::SetRegionCaptureCropId (element.cc:7389-7402): the
        // LayoutObject takes SetShouldDoFullPaintInvalidation so the crop ID
        // reaches PaintController::RecordRegionCaptureData. The ComputedStyle
        // is unchanged (a SetStyle with the same style invalidates nothing,
        // and SVG paint-only fast paths reject generic SVG objects), so the
        // element is delivered as element state its LayoutObject reads
        // (LayoutTreeUpdate::UpdateFromElement).
        self.ScheduleElementTrackingUpdate(node_id);
        true
    }
    /// Source: Element::SetTrackedElementSubRect. The descriptor is retained
    /// on the Element, sorted by feature, and forces a fresh fragment/paint
    /// export. Layout admission remains authoritative for inline-box creation.
    pub fn SetTrackedElementSubRect(
        &mut self,
        node_id: u64,
        tracked: TrackedElementSubRect,
    ) -> bool {
        if tracked.id == [0; 2] {
            invalid_argument("tracked element id must be non-null");
        }
        if let Some(relative) = tracked.sub_rect {
            if relative.width < 0 || relative.height < 0 {
                invalid_argument("tracked element sub-rect size must be nonnegative");
            }
        }
        let node = self
            .FindNodeById(node_id)
            .unwrap_or_else(|| invalid_argument("tracked element is missing"));
        if self.arena[node].Type() != DOMNodeType::kElement {
            invalid_argument("tracked element target must be an element");
        }
        let rects = &mut self.arena[node].EnsureTrackingData().rects;
        match rects.binary_search_by_key(&tracked.feature, |current| current.feature) {
            Ok(_) => invalid_argument("tracked element feature is already installed"),
            Err(index) => rects.insert(index, tracked),
        }
        self.ScheduleElementTrackingUpdate(node_id);
        true
    }
    /// Source: Element::ClearTrackedElementSubRect.
    pub fn ClearTrackedElementSubRect(&mut self, node_id: u64, feature: i32) -> bool {
        let Some(node) = self.FindNodeById(node_id) else {
            return false;
        };
        let Some(data) = self.arena[node].tracking.as_deref_mut() else {
            return false;
        };
        let Ok(index) = data
            .rects
            .binary_search_by_key(&feature, |rect| rect.feature)
        else {
            return false;
        };
        data.rects.remove(index);
        if data.rects.is_empty() && data.crop_id.is_none() {
            self.arena[node].tracking = None;
        }
        self.ScheduleElementTrackingUpdate(node_id);
        true
    }
    /// Element::SetTrackedElementSubRect / ClearTrackedElementSubRect
    /// (element.cc:7412-7452): the element's LayoutObject takes
    /// SetShouldDoFullPaintInvalidation and a LayoutInline re-evaluates
    /// UpdateShouldCreateBoxFragment. The ComputedStyle is unchanged, so the
    /// element is delivered as element state its LayoutObject reads
    /// (LayoutTreeUpdate::UpdateFromElement), not as a SetStyle.
    fn ScheduleElementTrackingUpdate(&mut self, node_id: u64) {
        self.paint_updates.paint_style_nodes.insert(node_id);
        self.layout_updates.geometry_input_nodes.insert(node_id);
        self.paint_updates.paint_style_requires_export = true;
        self.paint_updates
            .impact
            .Merge(crate::style_state::StyleUpdateImpact {
                paint: true,
                ..Default::default()
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DOMNamespace;

    fn rect(feature: i32) -> TrackedElementSubRect {
        TrackedElementSubRect {
            feature,
            id: [1, 2],
            should_add_to_compositor_frame_metadata: true,
            should_exclude_fixed_and_sticky_occlusions: false,
            sub_rect: None,
            frame_token: None,
            parent_frame_token: None,
        }
    }

    #[test]
    fn tracking_is_owned_by_the_element_and_released_with_the_last_feature() {
        let mut doc = PersistentDocument::new();
        let node = doc.CreateElementDefault(DOMNamespace::kHTML, "div".into());
        let id = doc.Node(node).Id();
        assert!(doc.Node(node).TrackedElementSubRects().is_empty());
        assert_eq!(doc.Node(node).RegionCaptureCropId(), None);
        assert!(!doc.ClearTrackedElementSubRect(id, 3));
        assert!(doc.Node(node).tracking.is_none());

        for feature in [3, 1, 2] {
            assert!(doc.SetTrackedElementSubRect(id, rect(feature)));
        }
        let snapshot = doc.Node(node).clone();
        assert!(!doc.ClearTrackedElementSubRect(id, 4));
        assert!(doc.ClearTrackedElementSubRect(id, 2));
        assert_eq!(doc.Node(node).TrackedElementSubRects(), &[rect(1), rect(3)]);
        assert!(doc.ClearTrackedElementSubRect(id, 1));
        assert!(doc.ClearTrackedElementSubRect(id, 3));
        assert!(doc.Node(node).tracking.is_none());
        assert_eq!(
            snapshot.TrackedElementSubRects(),
            &[rect(1), rect(2), rect(3)]
        );
    }

    #[test]
    fn crop_id_survives_final_tracking_removal_and_both_schedule_paint() {
        let mut doc = PersistentDocument::new();
        let node = doc.CreateElementDefault(DOMNamespace::kHTML, "div".into());
        let id = doc.Node(node).Id();
        assert!(doc.SetTrackedElementSubRect(id, rect(5)));
        assert!(doc.SetRegionCaptureCropId(id, [8, 9]));
        assert!(doc.paint_updates.paint_style_nodes.remove(&id));
        assert!(doc.layout_updates.geometry_input_nodes.remove(&id));
        assert!(doc.ClearTrackedElementSubRect(id, 5));
        assert!(doc.paint_updates.paint_style_nodes.contains(&id));
        assert!(doc.layout_updates.geometry_input_nodes.contains(&id));
        assert_eq!(doc.Node(node).RegionCaptureCropId(), Some([8, 9]));
        assert!(doc.Node(node).TrackedElementSubRects().is_empty());
    }
}
