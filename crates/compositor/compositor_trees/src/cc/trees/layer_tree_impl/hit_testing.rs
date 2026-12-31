//! Active-tree hit testing for cc input. All coordinates are in device space.
//! The host updates draw properties before lending a read-only tree.
use super::{kInvalidPropertyNodeId, LayerTreeImpl};
use crate::runtime::layer::CompositorLayer;
pub use compositor_input::input_types::{ElementId, InputLayerId};
use layerize_commit::geometry::SizeF;
pub use layerize_commit::geometry::{PointF, RectF};

/// Only identities from the current query may leave the borrowed tree.
#[derive(Clone, Copy, Debug)]
pub enum LayerHitTest {
    Point(PointF),
    Touch(RectF),
    Wheel(PointF),
}

impl LayerHitTest {
    fn bounds(self) -> RectF {
        match self {
            Self::Point(point) | Self::Wheel(point) => RectF::new(point, SizeF::default()),
            Self::Touch(rect) => rect,
        }
    }
}

/// The input handler owns scroll latching, reliability checks and fallback.
// Kept: cc::LayerTreeImpl (cc/trees/layer_tree_impl.cc:2699-3065).
pub trait ICompositorHitTestingEngine {
    fn FindLayer(
        &self,
        input: CompositorHitTestContext<'_>,
        query: LayerHitTest,
    ) -> Option<InputLayerId>;
    fn FindScrollLayers(
        &self,
        input: CompositorHitTestContext<'_>,
        point: PointF,
    ) -> Vec<InputLayerId>;
    fn FindFrameElementIdAtPoint(
        &self,
        input: CompositorHitTestContext<'_>,
        point: PointF,
    ) -> ElementId;
}

pub struct CompositorHitTestContext<'a> {
    pub(crate) tree: &'a LayerTreeImpl,
    pub(crate) use_opaqueness: bool,
}

impl<'a> CompositorHitTestContext<'a> {
    /// Front to back in paint order. A shared 3D sorting context may change depth order.
    pub fn layers(&self) -> impl Iterator<Item = HitTestLayer<'a>> + '_ {
        let tree = self.tree;
        tree.layer_list_
            .iter()
            .rev()
            .map(move |layer| HitTestLayer { tree, layer })
    }

    pub fn stops_scroll_search(&self, hit: HitTestLayer<'_>) -> bool {
        if self.use_opaqueness {
            hit.layer.OpaqueToHitTest(&self.tree.property_trees_)
        } else {
            hit.layer.IsScrollerOrScrollbar(&self.tree.property_trees_)
        }
    }
}

#[derive(Clone, Copy)]
pub struct HitTestLayer<'a> {
    tree: &'a LayerTreeImpl,
    layer: &'a CompositorLayer,
}

impl HitTestLayer<'_> {
    pub fn id(self) -> InputLayerId {
        InputLayerId {
            tree: self.tree.id,
            id: self.layer.id(),
        }
    }

    pub fn sorting_context(self) -> i32 {
        self.layer.GetSortingContextId(&self.tree.property_trees_)
    }

    pub fn is_3d_sorted(self) -> bool {
        self.layer.Is3dSorted(&self.tree.property_trees_)
    }

    // Source: cc/trees/layer_tree_impl.cc:2746-2818.
    pub fn matches(self, query: LayerHitTest) -> bool {
        let properties = &self.tree.property_trees_;
        match query {
            LayerHitTest::Point(_) => self.layer.HitTestable(properties),
            LayerHitTest::Touch(rect) => {
                self.layer.has_touch_action_regions()
                    && self.tree.PointHitsRegion(
                        &rect,
                        &self.layer.ScreenSpaceTransform(properties),
                        self.layer.GetAllTouchActionRegions(),
                        Some(self.layer),
                    )
            }
            LayerHitTest::Wheel(_) => self.tree.PointHitsRegion(
                &query.bounds(),
                &self.layer.ScreenSpaceTransform(properties),
                &self.layer.wheel_event_handler_region(),
                Some(self.layer),
            ),
        }
    }

    /// A clipped or out-of-bounds layer has no depth at this point.
    pub fn hit_distance(self, point: PointF) -> Option<f32> {
        let mut distance = 0.0;
        let depth = self.is_3d_sorted().then_some(&mut distance);
        self.tree
            .PointHitsLayer(self.layer, &point, depth)
            .then_some(distance)
    }

    pub fn frame_element_id(self) -> ElementId {
        self.tree.GetFrameElementIdForLayer(self.layer)
    }

    pub fn affected_by_mask(self) -> bool {
        self.tree
            .property_trees_
            .effect_tree()
            .HitTestMayBeAffectedByMask(self.layer.effect_tree_index())
    }
}

pub struct CompositorHitTestingEngine;

// Source: cc/trees/layer_tree_impl.cc:2699-2740,2973-3037.
fn closest<'a>(
    input: &CompositorHitTestContext<'a>,
    query: LayerHitTest,
    mut on_hit: impl FnMut(HitTestLayer<'a>),
) -> Option<HitTestLayer<'a>> {
    let point = query.bounds().CenterPoint();
    let mut best: Option<HitTestLayer<'a>> = None;
    let mut best_distance = f32::NEG_INFINITY;
    for layer in input.layers() {
        if !layer.matches(query) {
            continue;
        }
        let Some(distance) = layer.hit_distance(point) else {
            continue;
        };
        let in_front = best.is_some_and(|previous| {
            layer.sorting_context() == previous.sorting_context()
                && distance > best_distance + f32::EPSILON
        });
        if best.is_none() || in_front {
            best = Some(layer);
            best_distance = distance;
        }
        on_hit(layer);
    }
    best
}

impl ICompositorHitTestingEngine for CompositorHitTestingEngine {
    fn FindLayer(
        &self,
        input: CompositorHitTestContext<'_>,
        query: LayerHitTest,
    ) -> Option<InputLayerId> {
        closest(&input, query, |_| {}).map(HitTestLayer::id)
    }

    // Source: cc/trees/layer_tree_impl.cc:2821-2925.
    fn FindScrollLayers(
        &self,
        input: CompositorHitTestContext<'_>,
        point: PointF,
    ) -> Vec<InputLayerId> {
        let mut layers = Vec::new();
        let mut layers_3d = Vec::new();
        let mut first: Option<HitTestLayer<'_>> = None;
        for layer in input.layers() {
            if !layer.matches(LayerHitTest::Point(point)) {
                continue;
            }
            if first.is_some_and(|first| {
                layer.is_3d_sorted() && layer.sorting_context() != first.sorting_context()
            }) {
                continue;
            }
            let Some(distance) = layer.hit_distance(point) else {
                continue;
            };
            let first = *first.get_or_insert(layer);
            if first.is_3d_sorted() && layer.is_3d_sorted() {
                layers_3d.push((layer, distance));
            } else {
                layers.push(layer.id());
                if input.stops_scroll_search(layer) {
                    break;
                }
            }
        }
        if layers_3d.is_empty() {
            return layers;
        }
        layers_3d
            .sort_unstable_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        let mut result = Vec::with_capacity(layers_3d.len() + layers.len());
        for (layer, _) in layers_3d {
            result.push(layer.id());
            if input.stops_scroll_search(layer) {
                return result;
            }
        }
        result.extend(layers);
        result
    }

    // Source: cc/trees/layer_tree_impl.cc:2973-3065. Ambiguous frame ancestry
    // or a mask prevents attribution even if the nearest layer is known.
    fn FindFrameElementIdAtPoint(
        &self,
        input: CompositorHitTestContext<'_>,
        point: PointF,
    ) -> ElementId {
        let mut frames = std::collections::HashSet::new();
        let Some(hit) = closest(&input, LayerHitTest::Point(point), |layer| {
            frames.insert(layer.frame_element_id());
        }) else {
            return ElementId::default();
        };
        let transforms = input.tree.property_trees_.transform_tree();
        let mut id = hit.layer.transform_tree_index();
        while id != kInvalidPropertyNodeId {
            let node = transforms.Node(id);
            frames.remove(&node.visible_frame_element_id);
            if frames.is_empty() {
                break;
            }
            id = node.parent_frame_id;
        }
        if frames.is_empty() && !hit.affected_by_mask() {
            hit.frame_element_id()
        } else {
            ElementId::default()
        }
    }
}
