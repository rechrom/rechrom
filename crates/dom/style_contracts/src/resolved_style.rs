//! Retained output shared between style resolution and the owning node.
use foundation::Persistent;
use layout_style::style::computed_style::ComputedStyle as StyleComputedStyle;
use std::collections::HashMap;

// cpp: dom/document.h:169-196
#[derive(Clone)]
pub enum PseudoContent {
    Text(String),
    /// Ordered content retained until the selected inline factory creates
    /// the LayoutCounter. Values depend on the whole attached document.
    Counter(Persistent<layout_style::style::content_data::CounterContentData>),
    /// The retained computed style owns the gradient. A change of currentColor
    /// can invalidate the image even when the CSS image identity is unchanged.
    GeneratedImage {
        style_image: *mut layout_style::style::style_image::StyleImage,
        current_color: Option<foundation::Color>,
    },
    Image {
        resource_id: u64,
        natural_width: Option<f64>,
        natural_height: Option<f64>,
        resolution_scale: f64,
        known_to_be_opaque: bool,
        /// ImageContentData's StyleImage, owned by the pseudo element's
        /// `computed_style_owner` ContentData. ImageContentData::
        /// CreateLayoutObject hands it to the generated LayoutImage as its
        /// LayoutImageResourceStyleImage (core/style/content_data.cc).
        style_image: *mut layout_style::style::style_image::StyleImage,
    },
}

impl PartialEq for PseudoContent {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Text(a), Self::Text(b)) => a == b,
            (Self::Counter(a), Self::Counter(b)) => {
                a.Get() == b.Get()
                    || unsafe { a.Get().as_ref().zip(b.Get().as_ref()) }
                        .is_some_and(|(a, b)| a.EqualsCounter(b))
            }
            (
                Self::GeneratedImage {
                    style_image: a,
                    current_color: a_color,
                },
                Self::GeneratedImage {
                    style_image: b,
                    current_color: b_color,
                },
            ) => std::ptr::eq(*a, *b) && a_color == b_color,
            (
                Self::Image {
                    resource_id: a_id,
                    natural_width: a_width,
                    natural_height: a_height,
                    resolution_scale: a_scale,
                    known_to_be_opaque: a_opaque,
                    style_image: a_image,
                },
                Self::Image {
                    resource_id: b_id,
                    natural_width: b_width,
                    natural_height: b_height,
                    resolution_scale: b_scale,
                    known_to_be_opaque: b_opaque,
                    style_image: b_image,
                },
            ) => {
                a_id == b_id
                    && a_width == b_width
                    && a_height == b_height
                    && a_scale == b_scale
                    && a_opaque == b_opaque
                    && std::ptr::eq(*a_image, *b_image)
            }
            _ => false,
        }
    }
}

#[derive(Clone)]
pub struct PseudoElement {
    /// Owns the immutable Chromium style used by DOM, Layout and Paint.
    pub computed_style_owner: Persistent<StyleComputedStyle>,
    pub text: String,
    /// Ordered non-alt generated content. Chromium creates one anonymous
    /// layout child per ContentData node; `text` remains the concatenated view
    /// used by the current first-letter adapter.
    pub content: Vec<PseudoContent>,
    pub display_contents: bool,
    /// A generated ::before/::after whose computed display is list-item owns
    /// its own ::marker pseudo. The box and the cached pseudo style share the
    /// same canonical Chromium style owner.
    pub marker: Option<Box<PseudoElement>>,
}

impl PartialEq for PseudoElement {
    fn eq(&self, other: &Self) -> bool {
        self.computed_style_owner.Get() == other.computed_style_owner.Get()
            && self.text == other.text
            && self.content == other.content
            && self.display_contents == other.display_contents
            && self.marker == other.marker
    }
}

impl Default for PseudoElement {
    fn default() -> Self {
        Self {
            computed_style_owner: Persistent::default(),
            text: String::new(),
            content: Vec::new(),
            display_contents: false,
            marker: None,
        }
    }
}

impl PseudoElement {
    pub fn SamePaintInput(&self, other: &Self) -> bool {
        let equal = match (
            unsafe { self.computed_style_owner.Get().as_ref() },
            unsafe { other.computed_style_owner.Get().as_ref() },
        ) {
            (Some(a), Some(b)) => {
                layout_style::style::computed_style_base::ComputedStyleBase::FieldInvalidationDiff(
                    a, b,
                ) == 0
            }
            (None, None) => true,
            _ => false,
        };
        equal
            && self.text == other.text
            && self.content == other.content
            && self.display_contents == other.display_contents
            && match (&self.marker, &other.marker) {
                (Some(a), Some(b)) => a.SamePaintInput(b),
                (None, None) => true,
                _ => false,
            }
    }
    pub fn SetComputedStyleOwner(&mut self, owner: Persistent<StyleComputedStyle>) {
        self.computed_style_owner = owner;
    }
}

#[derive(Clone)]
pub struct ResolvedNodeStyle {
    /// Roots the immutable Chromium style used by the live LayoutObject tree.
    pub computed_style_owner: Persistent<StyleComputedStyle>,
    pub generates_box: bool,
    pub own_generates_box: bool,
    pub own_display_contents: bool,
    pub display_contents: bool,
    pub custom_properties: std::sync::Arc<HashMap<String, Option<String>>>,
    /// StyleBuilder's explicit-inheritance dependency after variable resolution.
    /// None denotes an external/old style without a dependency proof.
    pub has_explicit_inheritance: Option<bool>,
    // Blink resolves pending StyleImages while producing ComputedStyle. Keep
    // the corresponding immutable dependency list with that resolved result;
    // resource discovery must not re-walk every canonical style field on each
    // rendering opportunity.
    pub referenced_style_image_sources: std::sync::Arc<[String]>,
    pub before: Option<PseudoElement>,
    pub after: Option<PseudoElement>,
    pub first_letter: Option<PseudoElement>,
    pub placeholder: Option<PseudoElement>,
    /// Generated list marker style owned by the originating list item. The
    /// same canonical object is cached on the originating style under
    /// kPseudoIdMarker and is borrowed by Layout during attachment.
    pub marker: Option<PseudoElement>,
    /// ::backdrop of an element rendered in the top layer
    /// (Element::UpdateBackdropPseudoElement, element.cc:10641-10678). Its
    /// box is a LayoutView child placed right before the originating
    /// element's top-layer box.
    pub backdrop: Option<PseudoElement>,
    /// ::scroll-marker-group of a scroll container (or the document
    /// element) whose `scroll-marker-group` is `before` / `after`
    /// (Element::UpdatePseudoElement(kPseudoIdScrollMarkerGroupBefore /
    /// After), element.cc:5394-5436). Its box is a layout sibling of the
    /// originating element's box (a child for the document element).
    pub scroll_marker_group_before: Option<PseudoElement>,
    pub scroll_marker_group_after: Option<PseudoElement>,
    /// ::scroll-marker of an element below a scroller with a
    /// scroll-marker-group (element.cc:5406-5407). Its box is a child of
    /// that group's box (BlockNode::PopulateScrollMarkerGroup).
    pub scroll_marker: Option<PseudoElement>,
}

#[derive(Clone, Default, PartialEq)]
pub struct ResolvedStyleResources {
    // Source ContainerQueryEvaluator dimensions for SVG animated length units.
    // None means the embedding has not supplied a container-query environment;
    // Some(empty dimensions) means source selection found no eligible size.
    pub svg_length_container_sizes:
        Option<layout_style::css::css_to_length_conversion_data::ContainerSizes>,
    /// The same SVG animated-length numeric AST after StyleCascade token
    /// substitution. Layout borrows it without parser or custom-property data.
    pub svg_marker_resolved_lengths:
        Option<std::sync::Arc<layout_style::css::svg_length_value::SVGMarkerLengthValues>>,
    /// A <filter> element's or filter primitive's x, y, width and height
    /// after the same substitution.
    pub svg_region_resolved_lengths:
        Option<std::sync::Arc<layout_style::css::svg_length_value::SVGRegionLengthValues>>,
}

impl PartialEq for ResolvedNodeStyle {
    fn eq(&self, other: &Self) -> bool {
        self.computed_style_owner.Get() == other.computed_style_owner.Get()
            && self.generates_box == other.generates_box
            && self.own_generates_box == other.own_generates_box
            && self.own_display_contents == other.own_display_contents
            && self.display_contents == other.display_contents
            && (std::sync::Arc::ptr_eq(&self.custom_properties, &other.custom_properties)
                || self.custom_properties == other.custom_properties)
            && self.has_explicit_inheritance == other.has_explicit_inheritance
            && self.before == other.before
            && self.after == other.after
            && self.first_letter == other.first_letter
            && self.placeholder == other.placeholder
            && self.marker == other.marker
            && self.backdrop == other.backdrop
            && self.scroll_marker_group_before == other.scroll_marker_group_before
            && self.scroll_marker_group_after == other.scroll_marker_group_after
            && self.scroll_marker == other.scroll_marker
    }
}

impl Default for ResolvedNodeStyle {
    fn default() -> Self {
        Self {
            computed_style_owner: Persistent::default(),
            generates_box: true,
            own_generates_box: true,
            own_display_contents: false,
            display_contents: false,
            custom_properties: Default::default(),
            has_explicit_inheritance: None,
            referenced_style_image_sources: Default::default(),
            before: None,
            after: None,
            first_letter: None,
            placeholder: None,
            marker: None,
            backdrop: None,
            scroll_marker_group_before: None,
            scroll_marker_group_after: None,
            scroll_marker: None,
        }
    }
}

impl ResolvedNodeStyle {
    /// Borrow the canonical Chromium style rooted by this element.
    pub fn ComputedStyle(&self) -> Option<&StyleComputedStyle> {
        unsafe { self.computed_style_owner.Get().as_ref() }
    }

    pub fn SetComputedStyleOwner(&mut self, owner: Persistent<StyleComputedStyle>) {
        self.computed_style_owner = owner;
        self.referenced_style_image_sources = Default::default();
    }

    /// URLs referenced by the canonical computed style, including
    /// generated-content pseudos. Resource loading consumes this dependency
    /// view without re-parsing CSS or flattening StyleImage into DOM state.
    pub fn ReferencedStyleImageSources(&self) -> &[String] {
        self.referenced_style_image_sources.as_ref()
    }

    pub fn RefreshReferencedStyleImageSources(&mut self) {
        if self.computed_style_owner.Get().is_null() {
            return;
        }
        self.referenced_style_image_sources = StyleImageSources(self).into();
    }
}

fn CollectStyleImageSources(style: &StyleComputedStyle, output: &mut Vec<String>) {
    use layout_style::style::{
        content_data::ImageContentData, fill_layer::FillLayer, style_fetched_image::FetchedImage,
        style_image::StyleImage,
    };
    fn append(image: *mut StyleImage, output: &mut Vec<String>) {
        let Some(image) = (unsafe { image.as_ref() }) else {
            return;
        };
        let image = layout_style::style::style_mask_source_image::MaskSourceImage(image)
            .and_then(|mask| mask.FetchedImage())
            .unwrap_or(image);
        if let Some(image) = FetchedImage(image) {
            output.push(image.SourceURL().to_owned());
        }
    }
    fn layers(mut layer: *const FillLayer, output: &mut Vec<String>) {
        while let Some(current) = unsafe { layer.as_ref() } {
            append(current.GetImage(), output);
            layer = current.Next();
        }
    }
    layers(style.BackgroundLayers(), output);
    layers(style.MaskLayers(), output);
    append(style.BorderImageSource(), output);
    append(style.MaskBoxImageSource(), output);
    if let Some(reflection) = unsafe { style.BoxReflect().as_ref() } {
        append(reflection.Mask().GetImage(), output);
    }
    append(style.ListStyleImage().Get(), output);
    if let Some(shape) = unsafe { style.ShapeOutside().as_ref() } {
        append(shape.GetImage(), output);
    }
    if let Some(cursors) = unsafe { style.Cursors().as_ref() } {
        for cursor in cursors.iter() {
            append(cursor.GetImage(), output);
        }
    }
    let mut content = style.GetContentData();
    while let Some(pointer) = content {
        let data = unsafe { &*pointer };
        if data.IsImage() {
            append(
                unsafe { &*(pointer as *const ImageContentData) }.GetImage(),
                output,
            );
        }
        content = data.Next();
    }
}

fn StyleImageSources(style: &ResolvedNodeStyle) -> Vec<String> {
    let mut output = Vec::new();
    fn append_pseudo(pseudo: &PseudoElement, output: &mut Vec<String>) {
        if let Some(source) = unsafe { pseudo.computed_style_owner.Get().as_ref() } {
            CollectStyleImageSources(source, output);
        }
        if let Some(marker) = pseudo.marker.as_deref() {
            append_pseudo(marker, output);
        }
    }
    if let Some(source) = unsafe { style.computed_style_owner.Get().as_ref() } {
        CollectStyleImageSources(source, &mut output);
    }
    for pseudo in style
        .before
        .iter()
        .chain(style.after.iter())
        .chain(style.first_letter.iter())
        .chain(style.placeholder.iter())
        .chain(style.marker.iter())
        .chain(style.backdrop.iter())
        .chain(style.scroll_marker_group_before.iter())
        .chain(style.scroll_marker_group_after.iter())
        .chain(style.scroll_marker.iter())
    {
        append_pseudo(pseudo, &mut output);
    }
    output
}
