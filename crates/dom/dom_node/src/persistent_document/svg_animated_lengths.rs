//! Authored SVGAnimatedLengths belong to the element. A node snapshot
//! shares immutable values with Style but retains its own cache membership.
use super::{DOMNamespace, DOMNode, DOMNodeType};
use crate::supplementable::Supplement;
use std::{rc::Rc, sync::Arc};
use style_parser::svg_length_parser::{
    SVGFilterRegionElementKind, SVGMarkerLengthInputs, SVGRegionLengthInputs,
};

impl Supplement<DOMNode> for Arc<SVGMarkerLengthInputs> {}
impl Supplement<DOMNode> for Arc<SVGRegionLengthInputs> {}

impl DOMNode {
    // SVGAnimatedLength listens to attributes in the null namespace.
    // A prefixed attribute with the same local name must not seed the cache.
    fn SVGLengthAttribute(&self, name: &str) -> Option<String> {
        self.AttributesWithoutUpdate()
            .iter()
            .find(|attr| attr.namespace_uri.is_empty() && attr.local_name == name)
            .map(|attr| attr.value.clone())
    }

    // SVGAnimatedLength retains the authored value across style changes.
    // Both attribute replacement and removal invalidate the same input group.
    pub(super) fn InvalidateSVGLengthInputs(&mut self, name: &str) {
        match name {
            "markerWidth" | "markerHeight" | "refX" | "refY" => {
                self.supplements.Remove::<Arc<SVGMarkerLengthInputs>>();
            }
            "x" | "y" | "width" | "height" => {
                self.supplements.Remove::<Arc<SVGRegionLengthInputs>>();
            }
            _ => {}
        }
    }

    pub fn SVGLengthContainerSizes(
        &self,
    ) -> Option<layout_style::css::css_to_length_conversion_data::ContainerSizes> {
        self.resolved_style.Resources().svg_length_container_sizes
    }
    pub fn SVGMarkerLengthInputs(&self) -> Arc<SVGMarkerLengthInputs> {
        if let Some(inputs) = self.supplements.Get::<Arc<SVGMarkerLengthInputs>>() {
            return Arc::clone(&inputs);
        }
        let inputs = Arc::new(SVGMarkerLengthInputs::Parse(|name| {
            self.SVGLengthAttribute(name)
        }));
        self.supplements.Provide(Rc::new(inputs.clone()));
        inputs
    }

    pub fn SVGMarkerLengthValues(
        &self,
    ) -> Arc<layout_style::css::svg_length_value::SVGMarkerLengthValues> {
        self.resolved_style
            .Resources()
            .svg_marker_resolved_lengths
            .clone()
            .unwrap_or_else(|| self.SVGMarkerLengthInputs().Fallback())
    }
    /// Some for a `<filter>` element or a filter primitive: its x, y, width
    /// and height SVGAnimatedLengths (svg_filter_element.cc:36-60,
    /// svg_filter_primitive_standard_attributes.cc:41-65).
    pub fn SVGRegionLengthInputs(&self) -> Option<Arc<SVGRegionLengthInputs>> {
        if self.node_type != DOMNodeType::kElement || self.namespace != DOMNamespace::kSVG {
            return None;
        }
        let filter_element = SVGFilterRegionElementKind(self.name.as_str())?;
        if let Some(inputs) = self.supplements.Get::<Arc<SVGRegionLengthInputs>>() {
            return Some(Arc::clone(&inputs));
        }
        let inputs = Arc::new(SVGRegionLengthInputs::Parse(filter_element, |name| {
            self.SVGLengthAttribute(name)
        }));
        self.supplements.Provide(Rc::new(inputs.clone()));
        Some(inputs)
    }

    /// The region lengths after Style's token substitution, or the parsed
    /// values while Style has not resolved them.
    pub fn SVGRegionLengthValues(
        &self,
    ) -> Option<Arc<layout_style::css::svg_length_value::SVGRegionLengthValues>> {
        let inputs = self.SVGRegionLengthInputs()?;
        Some(
            self.resolved_style
                .Resources()
                .svg_region_resolved_lengths
                .clone()
                .unwrap_or_else(|| inputs.Fallback()),
        )
    }
}
