// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Immutable selector facts for a single-scope host. Tree links, layout,
//! event targets and the DOM arena remain the caller's responsibility.
use crate::persistent_document::*;
use memory_allocator::MemoryAllocator;
use std::{cell::OnceCell, sync::Arc};
use style_parser::svg_length_parser::{
    SVGFilterRegionElementKind, SVGMarkerLengthInputs, SVGRegionLengthInputs,
};

pub struct StyleNodeData {
    pub(super) id: u64,
    pub(super) node_type: DOMNodeType,
    pub(super) namespace: DOMNamespace,
    pub(super) tag: foundation::QualifiedName,
    pub(super) name: String,
    pub(super) data: String,
    pub(super) attributes: Vec<DOMAttribute>,
    values: Vec<SharedUTF16>,
    pub(super) input_type: Option<DOMInputType>,
    inline_style: OnceCell<cssom::CSSInlineStyle>,
    pub dirty: StyleDirtyFlags,
    marker: OnceCell<Arc<SVGMarkerLengthInputs>>,
    region: OnceCell<Arc<SVGRegionLengthInputs>>,
}

impl StyleNodeData {
    pub fn new(
        id: u64,
        node_type: DOMNodeType,
        namespace: DOMNamespace,
        name: String,
        data: String,
        attributes: Vec<DOMAttribute>,
    ) -> Self {
        let allocator = MemoryAllocator::default();
        let values: Vec<_> = attributes
            .iter()
            .map(|attr| DOMAttributeUTF16::new(attr, None, None, &allocator).value)
            .collect();
        let find = |key| {
            attributes
                .iter()
                .position(|a| a.namespace_uri.is_empty() && a.local_name == key)
        };
        let input_type = (node_type == DOMNodeType::kElement
            && namespace == DOMNamespace::kHTML
            && name == "input")
            .then(|| {
                DOMInputType::FromTypeAttribute(find("type").map(|i| attributes[i].value.as_str()))
            });

        Self {
            id,
            node_type,
            namespace,
            tag: ElementQualifiedName(namespace, &name),
            name,
            data,
            attributes,
            values,
            input_type,
            inline_style: Default::default(),
            dirty: Default::default(),
            marker: Default::default(),
            region: Default::default(),
        }
    }

    pub fn Id(&self) -> u64 {
        self.id
    }
    pub fn Type(&self) -> DOMNodeType {
        self.node_type
    }
    pub fn FindAttribute(&self, name: &str) -> Option<&DOMAttribute> {
        self.attributes.iter().find(|attr| attr.local_name == name)
    }
    pub(super) fn inline_style(&self) -> cssom::CSSInlineStyle {
        self.inline_style
            .get_or_init(|| {
                cssom::CSSInlineStyle::FromUTF16(
                    self.value("style").map_or(&[][..], |s| s.as_ref()),
                )
            })
            .clone()
    }
    pub(super) fn value(&self, name: &str) -> Option<&SharedUTF16> {
        self.attributes
            .iter()
            .position(|a| a.namespace_uri.is_empty() && a.local_name == name)
            .map(|i| &self.values[i])
    }
    fn length(&self, name: &str) -> Option<String> {
        self.attributes
            .iter()
            .find(|a| a.namespace_uri.is_empty() && a.local_name == name)
            .map(|a| a.value.clone())
    }
    pub(super) fn marker_lengths(&self) -> Arc<SVGMarkerLengthInputs> {
        self.marker
            .get_or_init(|| Arc::new(SVGMarkerLengthInputs::Parse(|name| self.length(name))))
            .clone()
    }
    pub(super) fn region_lengths(&self) -> Option<Arc<SVGRegionLengthInputs>> {
        if self.node_type != DOMNodeType::kElement || self.namespace != DOMNamespace::kSVG {
            return None;
        }
        let kind = SVGFilterRegionElementKind(&self.name)?;
        Some(
            self.region
                .get_or_init(|| {
                    Arc::new(SVGRegionLengthInputs::Parse(kind, |name| self.length(name)))
                })
                .clone(),
        )
    }
}
