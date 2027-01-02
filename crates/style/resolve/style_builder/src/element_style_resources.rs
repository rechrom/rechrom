//! Source: /Users/zhenghuaiyu/chromium/src/third_party/blink/renderer/core/css/resolver/
//! Chromium commit: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! The element's image and SVG resource loading, read by StyleBuilder while
//! it applies image-valued longhands.
#![allow(non_snake_case)]

use crate::longhand_dispatch::LonghandApplicationError;
use crate::style_builder::FetchedImageBinding;
use style_contracts::style_document::{StyleDocument, StyleRelation};
use layout_style::style::style_fetched_image::StyleFetchedImage;
use layout_style::style::style_image::StyleImage;


// cpp: element_style_resources.cc:374-390. The local/fetched mask decision.
pub fn LoadMaskSourceBranch<T>(
    is_local: bool,
    local: impl FnOnce() -> T,
    external: impl FnOnce() -> T,
) -> T {
    if is_local {
        local()
    } else {
        external()
    }
}

/// cpp: element_style_resources.h:64-95 ElementStyleResources: loads the images
/// and SVG resources a style references, for the element whose style is
/// being resolved (the originating element of a pseudo-element).
pub struct ElementStyleResources<'a> {
    document: &'a StyleDocument,
    originating_index: usize,
}

impl<'a> ElementStyleResources<'a> {
    pub fn new(document: &'a StyleDocument, originating_index: usize) -> Self {
        Self {
            document,
            originating_index,
        }
    }
}

impl ElementStyleResources<'_> {
    pub fn SVGResourceScope(
        &self,
    ) -> Option<layout_style::style::reference_clip_path_operation::SvgClipResourceScope> {
        Some(self.OriginatingScope())
    }

    fn OriginatingScope(&self) -> layout_style::style::reference_clip_path_operation::SvgClipResourceScope {
        let origin = self.document.Traverse(self.originating_index, StyleRelation::CorrespondingSVGElement)
            .First().unwrap_or(self.originating_index);
        let root = self.document.TreeScopeRoot(origin);
        layout_style::style::reference_clip_path_operation::SvgClipResourceScope {
            document_id: self.document.Query(self.document.Root()).DocumentInfo().handle.ArenaId(),
            tree_scope_id: self.document.Query(root).node.Id(),
        }
    }

    pub fn ResolveMaskSource(
        &self,
        value: &crate::css_values::CSSImageValue,
    ) -> Result<std::ptr::NonNull<StyleImage>, LonghandApplicationError> {
        use layout_style::style::style_mask_source_image::StyleMaskSourceImage;
        let local = value.url_data.unresolved_url.starts_with('#') || {
            let parsed = url::Url::parse(value.url_data.resolved_url.as_ref()).ok();
            let document = url::Url::parse(self.document.StyleSheets().ParserEnvironment().urls.document).ok();
            match (parsed, document) {
                (Some(mut a), Some(mut b)) => {
                    a.set_fragment(None);
                    b.set_fragment(None);
                    a == b
                }
                _ => false,
            }
        };
        LoadMaskSourceBranch(
            local,
            || {
                let image = foundation::MakeGarbageCollected(StyleMaskSourceImage::Local(
                    value.url_data.clone(),
                    self.OriginatingScope(),
                ));
                Ok(std::ptr::NonNull::new(image.cast()).unwrap())
            },
            || {
                let fetched = self.ResolveImage(value)?;
                let image = foundation::MakeGarbageCollected(StyleMaskSourceImage::Fetched(
                    value.url_data.clone(),
                    fetched.Image().as_ptr(),
                ));
                Ok(std::ptr::NonNull::new(image.cast()).unwrap())
            },
        )
    }

    pub fn ResolveImage(
        &self,
        value: &crate::css_values::CSSImageValue,
    ) -> Result<FetchedImageBinding, LonghandApplicationError> {
        self.ResolveImageWithResolution(value, 0.0)
    }

    pub fn ResolveImageWithResolution(
        &self,
        value: &crate::css_values::CSSImageValue,
        override_resolution: f32,
    ) -> Result<FetchedImageBinding, LonghandApplicationError> {
        let source = value.url_data.resolved_url.Utf8();
        use style_contracts::style_document::StyleImageResource;
        let (resource, content, failed, is_document_image) = match self.document.Query(self.originating_index).Image(&source) {
            StyleImageResource::Loaded { metadata, content, is_document } =>
                (Some(metadata), Some(content), false, is_document),
            StyleImageResource::Pending(content) => (None, Some(content), false, false),
            StyleImageResource::Failed(content) => (None, Some(content), true, false),
            StyleImageResource::Missing => (None, None, false, false),
        };
        let id = resource.map_or(0, |resource| resource.id);
        let natural_size = resource.map(|resource| {
            gfx::SizeF::new(
                (resource.natural_width * resource.resolution_scale) as f32,
                (resource.natural_height * resource.resolution_scale) as f32,
            )
        });
        let resource_resolution = resource.map_or(1.0, |resource| resource.resolution_scale as f32);
        let fetched = foundation::MakeGarbageCollected(StyleFetchedImage::new(
            value.url_data.clone(),
            id,
            natural_size,
            resource_resolution,
            override_resolution,
            is_document_image,
            resource.map_or_else(Default::default, |resource| resource.orientation),
            resource.is_some_and(|resource| resource.is_cors_same_origin),
            failed,
            resource.is_some_and(|resource| resource.known_to_be_opaque),
        ));
        if let Some(content) = content {
            unsafe { &mut *fetched }.SetResourceContent(content.Retain());
        }
        let image = std::ptr::NonNull::new(fetched.cast::<StyleImage>()).unwrap();
        if let Some(id) = std::num::NonZeroU64::new(id) {
            unsafe { FetchedImageBinding::FromResource(id, image) }
        } else {
            unsafe { FetchedImageBinding::FromUnpublished(image) }
        }
    }
}

