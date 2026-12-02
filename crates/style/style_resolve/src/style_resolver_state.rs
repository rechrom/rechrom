/*
 * Copyright (C) 1999 Lars Knoll (knoll@kde.org)
 * Copyright (C) 2003-2011 Apple Inc. All rights reserved.
 * GNU Library General Public License version 2 or later; see COPYING.LIB.
 */
// cpp: third_party/blink/renderer/core/css/resolver/style_resolver_state.h
// cpp: third_party/blink/renderer/core/css/resolver/style_resolver_state.cc
// Existing ComputedStyle/ComputedStyleBuilder and CSSValue are used directly.
// Persistent roots preserve the identity/lifetime of existing GC style objects.
// This source has no MatchResult field: callers use resolver::match_result.
// Source ledger (Chromium commit 6c1d401fcca5e1b0030563a90c2f2bba168e0c15):
// style_resolver_state.h: physical=412 effective=166 mapped=157 omitted=9 pending=0.
// style_resolver_state.cc: physical=570 effective=331 mapped=322 omitted=9 pending=0.
// Effective counts exclude copyright/comments, blanks, preprocessing/includes,
// namespaces and lines consisting only of braces/parentheses/semicolons.
// Header omitted: forward declarations 43-46, STACK_ALLOCATED 52, access labels
// 54/289 and deleted copy boilerplate 59-60 (the Rust state has no Clone).
// Implementation omitted: DCHECK 121/124/138 and metrics-only blocks 332-334,
// 362-367. The three metrics blocks' closing braces are excluded above.
//
// The state owns this element's resolution directly. Blink reaches the
// document's owners through `GetDocument()`; here the state holds them (media
// values, the @property and @function registries, the container-query
// evaluator, the image resources and the platform font metrics) together
// with the element's custom-property map, which Blink keeps in the
// ComputedStyleBuilder. The production StyleBuilder stages the
// FontDescription itself and the length conversion data reads font sizes
// from the builder when it converts, so FontBuilder's change notifications
// and the conversion data's font/line-height/anchor slots have no
// counterpart here; ElementStyleResources' pending images are loaded by the
// image resources while a longhand is applied (StyleBuilder), and the
// animation update and anchor evaluator are owned by the document engine.
#![allow(non_snake_case, non_camel_case_types)]

mod cascade_operations;

pub use cascade_operations::SupportsBaseAppearance;

use crate::custom_properties::{CustomProperties, SubstitutionContext};
use crate::layout_theme::SystemColorContext;
use crate::production_container_runtime::ProductionContainerRuntime;
use crate::production_style_builder::{ColorSchemeSettings, ElementStyleResources, FontMetricsResolver};
use crate::style_cascade::apply::{CascadeFallback, StyleCascadeInputs};
use foundation::{
    gfx, CSSPropertyID, CSSValueID, EDisplay, EInsideLink, ETextOrientation, Persistent,
    WritingMode,
};
use layout_style::style::color_scheme::mojom::blink::ColorScheme;
use layout_style::style::computed_style::{ComputedStyle, ComputedStyleBuilder};
use layout_style::style::computed_style_base::IsAtShadowBoundary;
use layout_style::style::computed_style_constants::{IsHighlightPseudoElement, PseudoId};
use layout_style::style::computed_style_initial_values::ComputedStyleInitialValues;
use layout_style::style::position_area::PositionArea;
use layout_style::style::style_position_anchor::StylePositionAnchor;
use layout_style::style::text_size_adjust::TextSizeAdjust;
use std::cell::{Cell, OnceCell, Ref, RefCell, RefMut};
use std::collections::HashSet;
use std::rc::Rc;
use style_model::css_parser_mode::CSSParserMode;
use style_model::properties::css_property::{CSSProperty, Flags as PropertyFlags};
use style_parser::css_value::{CSSValue, CSSValuePayload};
use style_sheets::media_queries::MediaValuesCachedData;
use style_sheets::production_style_sheet::ProductionFunctionRegistry;
use style_sheets::property_registry::PropertyRegistry;

pub type ComputedStyleHandle = Persistent<ComputedStyle>;
pub type ResolverValue = CSSValue;
pub type ResolverURIValue = style_parser::production_css_value::CSSURIValue;

// Required StyleRequest::RequestType dependency, style_request.h:42.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StyleResolverRequestType {
    kForRenderer,
    kForComputedStyle,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueResolutionMode {
    Const,
    Mutable,
}

/// cpp: element_resolve_context.h ElementResolveContext. The element (a
/// document node index), its parent and root element styles, and the pseudo
/// type the styled element represents.
#[derive(Clone)]
pub struct ElementResolveContext {
    pub(crate) node: Option<usize>,
    pub(crate) parent: Option<ComputedStyleHandle>,
    pub(crate) root: Option<ComputedStyleHandle>,
    pub(crate) pseudo_id: PseudoId,
}
impl ElementResolveContext {
    pub fn new(
        node: Option<usize>,
        parent: Option<ComputedStyleHandle>,
        root: Option<ComputedStyleHandle>,
        pseudo_id: PseudoId,
    ) -> Self {
        Self {
            node,
            parent,
            root,
            pseudo_id,
        }
    }
}

/// cpp: style_request.h StyleRequest: the requested pseudo-element and the
/// originating element's style.
#[derive(Clone)]
pub struct StyleRequest {
    pub pseudo_id: PseudoId,
    pub originating_style: Option<ComputedStyleHandle>,
}
impl Default for StyleRequest {
    fn default() -> Self {
        Self {
            pseudo_id: PseudoId::kPseudoIdNone,
            originating_style: None,
        }
    }
}

// Source: core/css/css_to_length_conversion_data.h:157-184,404-411.
// Keep the production converter's actual viewport-unit environment in the
// resolver state. StyleCascade mutates this copy after resolving the root
// scrollbar properties; subsequent longhand conversion must not keep reading
// the document-wide, unsubtracted media environment.
#[derive(Default)]
pub struct CSSToLengthConversionData {
    pub media: MediaValuesCachedData,
}
impl CSSToLengthConversionData {
    // cpp: css_to_length_conversion_data.cc SubtractScrollbars.
    fn SubtractScrollbars(&mut self, scrollbars: &gfx::Size) {
        let width = f64::from(scrollbars.width());
        let height = f64::from(scrollbars.height());
        self.media.viewport_width -= width;
        self.media.viewport_height -= height;
        self.media.large_viewport_width -= width;
        self.media.large_viewport_height -= height;
        self.media.small_viewport_width -= width;
        self.media.small_viewport_height -= height;
        self.media.dynamic_viewport_width -= width;
        self.media.dynamic_viewport_height -= height;
    }
}
/// cpp: css_to_length_conversion_data.h ContainerSizes.
#[derive(Clone, Copy, Default)]
pub struct ContainerSizes {
    width: Option<f64>,
    height: Option<f64>,
}
fn InstallContainerConversionContext(
    mut media: MediaValuesCachedData,
    containers: ContainerSizes,
    writing_mode: WritingMode,
) -> MediaValuesCachedData {
    media.style_container_width = containers.width;
    media.style_container_height = containers.height;
    media.style_writing_mode = Some(writing_mode);
    media
}

fn StyleRef(style: &ComputedStyleHandle) -> &ComputedStyle {
    let pointer = style.Get();
    assert!(
        !pointer.is_null(),
        "computed style handle must retain a style"
    );
    // Persistent checks that this is a live managed address and roots it for
    // the entire borrow; cloning a handle retains the same style allocation.
    unsafe { &*pointer }
}

// cpp: style_resolver_state.cc:45-78
fn MayReturnNullRenderingStyleForPseudoElement(
    id: PseudoId,
    parent: Option<&ComputedStyle>,
) -> bool {
    if id == PseudoId::kPseudoIdColumn {
        return false;
    }
    if id == PseudoId::kPseudoIdScrollMarkerGroup {
        return parent
            .expect("scroll-marker-group requires parent style")
            .ScrollMarkerGroupNone();
    }
    true
}

// cpp: style_resolver_state.h:324-407
pub struct StyleResolverState<'a> {
    element_context_: Rc<ElementResolveContext>,
    style_builder_: RefCell<Option<ComputedStyleBuilder>>,
    length_conversion_flags_: Cell<u32>,
    css_to_length_conversion_data_dirty_: Cell<bool>,
    css_to_length_conversion_data_: RefCell<CSSToLengthConversionData>,
    parent_style_: RefCell<Option<ComputedStyleHandle>>,
    layout_parent_style_: RefCell<Option<ComputedStyleHandle>>,
    old_style_: RefCell<Option<ComputedStyleHandle>>,
    pseudo_request_type_: StyleResolverRequestType,
    styled_element_: Option<Rc<ElementResolveContext>>,
    pseudo_id_: PseudoId,
    inside_link_: Cell<Option<EInsideLink>>,
    originating_element_style_: Option<ComputedStyleHandle>,
    is_for_highlight_: bool,
    can_trigger_animations_: bool,
    had_no_matched_properties_: Cell<bool>,
    conditionally_affects_animations_: Cell<bool>,
    affects_compositor_snapshots_: Cell<bool>,
    rejected_legacy_overlapping_: Cell<bool>,
    has_tree_scoped_reference_: Cell<bool>,
    has_unsupported_guaranteed_invalid_: Cell<bool>,

    // The document's owners (Blink: GetDocument() and its StyleEngine).
    document: Option<&'a dom::Document>,
    media: MediaValuesCachedData,
    root_font_size: f32,
    color_scheme_settings: ColorSchemeSettings,
    system_colors: SystemColorContext,
    text_link_text_color: Option<foundation::Color>,
    link_color: Option<foundation::Color>,
    visited_link_color: Option<foundation::Color>,
    active_link_color: Option<foundation::Color>,
    transparent_image: OnceCell<Rc<ResolverValue>>,
    document_element: OnceCell<Rc<ElementResolveContext>>,
    document_element_style: OnceCell<ComputedStyleHandle>,
    is_document_element: Cell<bool>,
    property_registry: Option<&'a PropertyRegistry>,
    function_registry: Option<&'a ProductionFunctionRegistry>,
    container_runtime: Option<&'a ProductionContainerRuntime<'a>>,
    // Kept: platform service injected by the embedding (AGENTS 1.5).
    font_metrics: Option<&'a dyn FontMetricsResolver>,
    // cpp: ElementStyleResources (image and SVG resource loading).
    image_resolver: Option<&'a ElementStyleResources<'a>>,
    substitution_context: SubstitutionContext<'a>,
    // cpp: ComputedStyleBuilder::variables. Blink stores the element's
    // custom-property data in the builder; the port keeps it beside it.
    custom_properties: RefCell<CustomProperties>,
    parent_custom_properties: Option<&'a CustomProperties>,
    referenced_custom_properties: RefCell<HashSet<std::string::String>>,
    local_custom_properties: RefCell<HashSet<std::string::String>>,
    fallback: RefCell<Vec<CascadeFallback>>,
}

impl<'a> StyleResolverState<'a> {
    // cpp: style_resolver_state.cc:67-78,98-139. `media` is the document's
    // media environment (the caller moves or copies it out of `inputs`).
    // `custom_properties` seeds the builder's variables; without one the
    // element starts from its parent's inherited and the registered initial
    // values.
    pub fn new(
        inputs: &StyleCascadeInputs<'a>,
        media: MediaValuesCachedData,
        custom_properties: Option<CustomProperties>,
        element: Rc<ElementResolveContext>,
        request: &StyleRequest,
    ) -> Self {
        let pseudo_id = request.pseudo_id;
        let mut styled_element = Some(element.clone());
        if pseudo_id != PseudoId::kPseudoIdNone {
            // cpp: Element::GetStyledPseudoElement.
            styled_element = Some(Rc::new(ElementResolveContext {
                node: element.node,
                parent: element.parent.clone(),
                root: element.root.clone(),
                pseudo_id,
            }));
        }
        let is_for_highlight = IsHighlightPseudoElement(pseudo_id);
        let mut parent = None;
        let mut layout_parent = None;
        if !is_for_highlight {
            parent = element.parent.clone();
            layout_parent = element.parent.clone();
        }
        if layout_parent.is_none() {
            layout_parent = parent.clone();
        }
        let has_seed = custom_properties.is_some();
        let root_style = element.root.clone();
        let state = Self {
            element_context_: element,
            style_builder_: RefCell::new(None),
            length_conversion_flags_: Cell::new(0),
            css_to_length_conversion_data_dirty_: Cell::new(false),
            css_to_length_conversion_data_: RefCell::new(CSSToLengthConversionData::default()),
            parent_style_: RefCell::new(parent),
            layout_parent_style_: RefCell::new(layout_parent),
            old_style_: RefCell::new(None),
            pseudo_request_type_: StyleResolverRequestType::kForComputedStyle,
            styled_element_: styled_element,
            pseudo_id_: pseudo_id,
            inside_link_: Cell::new(None),
            originating_element_style_: request.originating_style.clone(),
            is_for_highlight_: is_for_highlight,
            can_trigger_animations_: false,
            had_no_matched_properties_: Cell::new(false),
            conditionally_affects_animations_: Cell::new(false),
            affects_compositor_snapshots_: Cell::new(false),
            rejected_legacy_overlapping_: Cell::new(false),
            has_tree_scoped_reference_: Cell::new(false),
            has_unsupported_guaranteed_invalid_: Cell::new(false),
            document: inputs.document,
            media,
            root_font_size: inputs.root_font_size,
            color_scheme_settings: inputs.color_scheme_settings,
            system_colors: inputs.system_colors,
            text_link_text_color: inputs.text_link_text_color,
            link_color: inputs.link_color,
            visited_link_color: inputs.visited_link_color,
            active_link_color: inputs.active_link_color,
            transparent_image: OnceCell::new(),
            document_element: OnceCell::new(),
            document_element_style: OnceCell::new(),
            is_document_element: Cell::new(inputs.is_document_element),
            property_registry: inputs.property_registry,
            function_registry: inputs.function_registry,
            container_runtime: inputs.container_runtime,
            font_metrics: inputs.font_metrics,
            image_resolver: inputs.image_resolver,
            substitution_context: inputs.substitution_context,
            custom_properties: RefCell::new(custom_properties.unwrap_or_default()),
            parent_custom_properties: inputs.parent_custom_properties,
            referenced_custom_properties: RefCell::new(HashSet::new()),
            local_custom_properties: RefCell::new(HashSet::new()),
            fallback: RefCell::new(Vec::new()),
        };
        if let Some(root) = root_style {
            let _ = state.document_element_style.set(root);
        }
        // cpp: style_resolver_state.cc:98-139 css_to_length_conversion_data_
        // starts from the element's document viewport.
        *state.css_to_length_conversion_data_.borrow_mut() = CSSToLengthConversionData {
            media: state.LengthConversionMedia(),
        };
        if !has_seed {
            // cpp: ComputedStyleBuilder's inherited/non-inherited variable data
            // is initialized with the rest of the style; establish the
            // equivalent base before StyleCascade resolves declarations.
            let seed =
                state.DefaultCustomProperties(state.parent_custom_properties, state.media.em_size);
            *state.custom_properties.borrow_mut() = seed;
        }
        state
    }
    /// The document element's own resolution: IsRootElement() in StyleCascade
    /// compares against this context.
    pub(crate) fn SetDocumentElement(&self, element: Rc<ElementResolveContext>) {
        let _ = self.document_element.set(element);
    }
    // cpp: style_resolver_state.cc:147-177
    pub fn IsInheritedForUnset(&self, property: &CSSProperty) -> bool {
        property.IsInherited() || self.IsForHighlight()
    }
    pub fn InsideLink(&self) -> EInsideLink {
        if let Some(value) = self.inside_link_.get() {
            return value;
        }
        let parent = self.ParentStyle();
        let mut inside = parent
            .as_ref()
            .map_or(EInsideLink::kNotInsideLink, |parent| {
                StyleRef(parent).InsideLink()
            });
        // cpp: Element::IsLink() / IsInCanvasSubtree(); the production element
        // context is never a link, so only highlight pseudos take the link
        // state.
        if self.IsForHighlight() {
            inside = self.ElementLinkState();
        }
        self.inside_link_.set(Some(inside));
        inside
    }
    // cpp: style_resolver_state.cc:179-196
    pub fn TakeStyle(&self) -> Option<ComputedStyleHandle> {
        if self.had_no_matched_properties_.get()
            && MayReturnNullRenderingStyleForPseudoElement(
                self.GetElement().pseudo_id,
                self.ParentStyle().as_ref().map(StyleRef),
            )
            && self.pseudo_request_type_ == StyleResolverRequestType::kForRenderer
        {
            return None;
        }
        Some(Persistent::from_ptr(
            self.StyleBuilderMut().TakeStyle().cast_mut(),
        ))
    }
    pub fn CloneStyle(&self) -> Option<ComputedStyleHandle> {
        if self.had_no_matched_properties_.get()
            && self.pseudo_request_type_ == StyleResolverRequestType::kForRenderer
        {
            return None;
        }
        Some(Persistent::from_ptr(
            self.StyleBuilder().CloneStyle().cast_mut(),
        ))
    }
    // cpp: style_resolver_state.cc:198-217
    fn UpdateLengthConversionData(&self) {
        let builder = self.StyleBuilder();
        let containers = self.NewContainerSizes(self.ContainerUnitContext());
        let data = CSSToLengthConversionData {
            media: InstallContainerConversionContext(
                self.LengthConversionMedia(),
                containers,
                builder.GetWritingMode(),
            ),
        };
        *self.css_to_length_conversion_data_.borrow_mut() = data;
        self.css_to_length_conversion_data_dirty_.set(false);
    }
    // cpp: style_resolver_state.cc:219-247
    pub fn UnzoomedLengthConversionData(&self) -> CSSToLengthConversionData {
        let containers = self.NewContainerSizes(self.ContainerUnitContext());
        CSSToLengthConversionData {
            media: InstallContainerConversionContext(
                self.LengthConversionMedia(),
                containers,
                self.StyleBuilder().GetWritingMode(),
            ),
        }
    }
    // cpp: style_resolver_state.cc:249-259. Without a StyleRecalcContext the
    // container-unit context is the flat-tree parent.
    fn ContainerUnitContext(&self) -> Option<Rc<ElementResolveContext>> {
        self.FlatTreeParentElement(&self.GetElement())
    }
    // cpp: FlatTreeTraversal::ParentElement.
    fn FlatTreeParentElement(
        &self,
        element: &ElementResolveContext,
    ) -> Option<Rc<ElementResolveContext>> {
        let runtime = self.container_runtime?;
        let node = element.node?;
        let context = if element.pseudo_id == PseudoId::kPseudoIdNone {
            runtime.FlatTreeParentElement(node)?
        } else {
            node
        };
        Some(Rc::new(ElementResolveContext {
            node: Some(context),
            parent: None,
            root: element.root.clone(),
            pseudo_id: PseudoId::kPseudoIdNone,
        }))
    }
    // cpp: css_to_length_conversion_data.cc ContainerSizes(Element*).
    fn NewContainerSizes(&self, element: Option<Rc<ElementResolveContext>>) -> ContainerSizes {
        let Some((runtime, node)) = self
            .container_runtime
            .zip(element.and_then(|element| element.node))
        else {
            return ContainerSizes::default();
        };
        let (width, height) = runtime.ContainerUnitSizes(node);
        ContainerSizes { width, height }
    }
    // cpp: style_resolver_state.cc:261-279
    pub fn SetParentStyle(&self, parent: Option<ComputedStyleHandle>) {
        *self.parent_style_.borrow_mut() = parent;
        if self.style_builder_.borrow().is_some() {
            self.InvalidateLengthConversionData();
        }
    }
    pub fn SetLayoutParentStyle(&self, parent: Option<ComputedStyleHandle>) {
        *self.layout_parent_style_.borrow_mut() = parent;
    }
    // cpp: style_resolver_state.cc:321-381. Use-counter-only blocks omitted.
    pub fn SetZoom(&self, zoom: f32) {
        let parent = self.ParentStyle();
        let parent_zoom = parent
            .as_ref()
            .map_or_else(ComputedStyleInitialValues::InitialZoom, |style| {
                StyleRef(style).EffectiveZoom()
            });
        let mut builder = self.StyleBuilderMut();
        builder.SetZoom(zoom);
        builder.SetEffectiveZoom(parent_zoom * zoom);
    }
    pub fn SetEffectiveZoom(&self, zoom: f32) {
        self.StyleBuilderMut().SetEffectiveZoom(zoom);
    }
    pub fn SetWritingMode(&self, writing_mode: WritingMode) {
        if self.StyleBuilder().GetWritingMode() == writing_mode {
            return;
        }
        self.StyleBuilderMut().SetWritingMode(writing_mode);
        self.InvalidateLengthConversionData();
    }
    pub fn SetTextSizeAdjust(&self, adjust: TextSizeAdjust) {
        if *self.StyleBuilder().GetTextSizeAdjust() == adjust {
            return;
        }
        self.StyleBuilderMut().SetTextSizeAdjust(&adjust);
        self.InvalidateLengthConversionData();
    }
    pub fn SetTextOrientation(&self, orientation: ETextOrientation) {
        if self.StyleBuilder().GetTextOrientation() != orientation {
            self.StyleBuilderMut().SetTextOrientation(orientation);
        }
    }
    // cpp: style_resolver_state.cc:383-441. Without an AnchorEvaluator the
    // position-area offsets stay unresolved.
    pub fn SetPositionAnchor(&self, anchor: &StylePositionAnchor) {
        if self.StyleBuilder().PositionAnchor() == anchor {
            return;
        }
        self.StyleBuilderMut().SetPositionAnchor(anchor);
    }
    pub fn SetPositionArea(&self, area: PositionArea) {
        if *self.StyleBuilder().GetPositionArea() == area {
            return;
        }
        self.StyleBuilderMut().SetPositionArea(&area);
        if area.IsNone() {
            return;
        }
        self.StyleBuilderMut().SetHasAnchorFunctions();
    }
    // cpp: style_resolver_state.cc:443-469
    pub fn GetParserMode(&self) -> CSSParserMode {
        if self.document.is_some_and(|document| {
            document.GetCompatibilityMode() == dom::persistent_document::CompatibilityMode::kQuirks
        }) {
            CSSParserMode::kHTMLQuirksMode
        } else {
            CSSParserMode::kHTMLStandardMode
        }
    }
    pub fn ResolveLightDarkPair(&self, value: Rc<ResolverValue>) -> Rc<ResolverValue> {
        if let CSSValuePayload::kLightDarkValuePairClass(pair) = value.Payload() {
            let resolved = if self.StyleBuilder().UsedColorScheme() == ColorScheme::kLight {
                pair.AsValuePair().first.clone()
            } else {
                pair.AsValuePair().second.clone()
            };
            return self.ResolveLightDarkPair(resolved);
        }
        value
    }
    // cpp: style_resolver_state.cc:83-94,471-514. Gradient, image-set and
    // cross-fade values keep their specified light-dark() pairs: their
    // per-stop resolution happens when the StyleImage is created.
    fn TransparentImage(&self) -> Rc<ResolverValue> {
        self.transparent_image
            .get_or_init(|| {
                // cpp: CSSColorImageValue (transparent). Not translated yet.
                self.unsupported("color-image");
                self.unset()
            })
            .clone()
    }
    fn IsNoneValue(&self, value: &ResolverValue) -> bool {
        matches!(value.Payload(), CSSValuePayload::kIdentifierClass(ident) if ident.0 == CSSValueID::kNone)
    }
    fn ResolveGradientsImpl(
        &self,
        value: Rc<ResolverValue>,
        _mode: ValueResolutionMode,
    ) -> Rc<ResolverValue> {
        let was_pair = value.IsLightDarkValuePair();
        let resolved = self.ResolveLightDarkPair(value);
        if was_pair && self.IsNoneValue(&resolved) {
            return self.TransparentImage();
        }
        resolved
    }
    pub fn ResolveGradients(&self, value: Rc<ResolverValue>) -> Rc<ResolverValue> {
        self.ResolveGradientsImpl(value, ValueResolutionMode::Const)
    }
    pub fn ResolveGradientsMutable(&self, value: Rc<ResolverValue>) -> Rc<ResolverValue> {
        self.ResolveGradientsImpl(value, ValueResolutionMode::Mutable)
    }
    // cpp: style_resolver_state.cc:516-544. The StyleBuilder already staged
    // the FontDescription; the conversion data reads font sizes from the
    // builder, so there is no cached font-size slot to refresh.
    pub fn UpdateFont(&self) {}
    // cpp: style_resolver_state.cc UpdateLineHeight. Line-height units read
    // the builder at conversion time (see UpdateFont).
    pub fn UpdateLineHeight(&self) {}
    pub fn CanAffectAnimations(&self) -> bool {
        self.conditionally_affects_animations_.get() || self.StyleBuilder().CanAffectAnimations()
    }
    // cpp: style_resolver_state.cc:546-568
    pub fn SetComputedStyleFlagsFromAuthorFlags(&self, flags: PropertyFlags) {
        if flags & CSSProperty::kBackground != 0 {
            self.StyleBuilderMut().SetHasAuthorBackground();
        }
        if flags & CSSProperty::kBorder != 0 {
            self.StyleBuilderMut().SetHasAuthorBorder();
        }
        if flags & CSSProperty::kBorderRadius != 0 {
            self.StyleBuilderMut().SetHasAuthorBorderRadius();
        }
        if (self.InsideLink() != EInsideLink::kInsideVisitedLink
            && flags & CSSProperty::kHighlightColors != 0)
            || (self.InsideLink() == EInsideLink::kInsideVisitedLink
                && flags & CSSProperty::kVisitedHighlightColors != 0)
        {
            self.StyleBuilderMut().SetHasAuthorHighlightColors();
        }
    }

    // cpp: style_resolver_state.h:62-318 (inline/accessor bodies)
    pub fn IsForPseudoElement(&self) -> bool {
        self.pseudo_id_ != PseudoId::kPseudoIdNone
    }
    pub fn GetStyledElement(&self) -> Option<Rc<ElementResolveContext>> {
        self.styled_element_.clone()
    }
    pub fn GetElement(&self) -> Rc<ElementResolveContext> {
        self.element_context_.clone()
    }
    pub fn GetUltimateOriginatingElementOrSelf(&self) -> Rc<ElementResolveContext> {
        self.element_context_.clone()
    }
    pub fn RootElementStyle(&self) -> Option<ComputedStyleHandle> {
        self.element_context_.root.clone()
    }
    pub fn ElementLinkState(&self) -> EInsideLink {
        EInsideLink::kNotInsideLink
    }
    pub fn CreateNewClonedStyle(&self, style: &ComputedStyle) {
        *self.style_builder_.borrow_mut() = Some(ComputedStyleBuilder::from_style(style));
        self.InvalidateLengthConversionData();
    }
    pub fn CreateNewStyle(
        &self,
        noninherited: &ComputedStyle,
        parent: &ComputedStyle,
        boundary: Option<IsAtShadowBoundary>,
    ) {
        *self.style_builder_.borrow_mut() = Some(ComputedStyleBuilder::from_initial_and_parent(
            noninherited,
            parent,
            boundary.unwrap_or(IsAtShadowBoundary::kNotAtShadowBoundary),
        ));
        self.InvalidateLengthConversionData();
    }
    /// Installs an existing builder as this state's style builder.
    ///
    /// cpp: style_resolver.cc:1958-2095 (StyleResolver::ApplyBaseStyle MISU
    /// branch). Blink keeps exactly one StyleResolverState whose builder is
    /// the clone of the element's previous style; the inline declarations are
    /// applied to that same builder. The builder is lent to this state for
    /// StyleBuilder::ApplyProperty instead of first creating a throwaway
    /// `CreateNewStyle` builder and swapping. Like CreateNewClonedStyle, the
    /// length conversion data is recomputed lazily from the installed builder
    /// on its first use.
    pub fn SetStyleBuilder(&self, builder: ComputedStyleBuilder) {
        *self.style_builder_.borrow_mut() = Some(builder);
        self.InvalidateLengthConversionData();
    }
    /// Returns the builder lent by `SetStyleBuilder` (or created by
    /// CreateNewStyle / CreateNewClonedStyle) without taking a style.
    pub fn TakeStyleBuilder(&self) -> ComputedStyleBuilder {
        self.style_builder_
            .borrow_mut()
            .take()
            .expect("style builder must be initialized")
    }
    pub fn StyleBuilder(&self) -> Ref<'_, ComputedStyleBuilder> {
        Ref::map(self.style_builder_.borrow(), |builder| {
            builder.as_ref().expect("style builder must be initialized")
        })
    }
    pub fn StyleBuilderMut(&self) -> RefMut<'_, ComputedStyleBuilder> {
        RefMut::map(self.style_builder_.borrow_mut(), |builder| {
            builder.as_mut().expect("style builder must be initialized")
        })
    }
    pub fn CssToLengthConversionData(&self) -> Ref<'_, CSSToLengthConversionData> {
        if self.css_to_length_conversion_data_dirty_.get() {
            self.UpdateLengthConversionData();
        }
        self.css_to_length_conversion_data_.borrow()
    }
    fn MutableCssToLengthConversionData(&self) -> RefMut<'_, CSSToLengthConversionData> {
        if self.css_to_length_conversion_data_dirty_.get() {
            self.UpdateLengthConversionData();
        }
        self.css_to_length_conversion_data_.borrow_mut()
    }
    // cpp: style_resolver_state.h TakeLengthConversionFlags. Blink only
    // exchanges the accumulated flags with zero. Flags are added while a
    // value is converted, never while the conversion data is rebuilt, so a
    // dirty conversion data object is not recomputed (with its container
    // size lookup) just to read them.
    pub fn TakeLengthConversionFlags(&self) -> u32 {
        self.length_conversion_flags_.replace(0)
    }
    pub fn AddLengthConversionFlags(&self, flags: u32) {
        self.length_conversion_flags_
            .set(self.length_conversion_flags_.get() | flags);
    }
    pub fn SubtractScrollbarsFromViewportUnits(&self, scrollbars: &gfx::Size) {
        self.MutableCssToLengthConversionData()
            .SubtractScrollbars(scrollbars);
    }
    pub fn ParentStyle(&self) -> Option<ComputedStyleHandle> {
        self.parent_style_.borrow().clone()
    }
    /// cpp: style_resolver_state.h `const ComputedStyle* ParentStyle() const`.
    /// Borrow the retained parent for the duration of one property
    /// application without allocating another Persistent root. Callers must
    /// not hold it across SetParentStyle.
    pub fn ParentStyleRef(&self) -> Ref<'_, Option<ComputedStyleHandle>> {
        self.parent_style_.borrow()
    }
    pub fn LayoutParentStyle(&self) -> Option<ComputedStyleHandle> {
        self.layout_parent_style_.borrow().clone()
    }
    pub fn SetOldStyle(&self, style: Option<ComputedStyleHandle>) {
        *self.old_style_.borrow_mut() = style;
    }
    pub fn OldStyle(&self) -> Option<ComputedStyleHandle> {
        self.old_style_.borrow().clone()
    }
    pub fn OriginatingElementStyle(&self) -> Option<ComputedStyleHandle> {
        self.originating_element_style_.clone()
    }
    pub fn IsForHighlight(&self) -> bool {
        self.is_for_highlight_
    }
    pub fn CanTriggerAnimations(&self) -> bool {
        self.can_trigger_animations_
    }
    pub fn HadNoMatchedProperties(&self) -> bool {
        self.had_no_matched_properties_.get()
    }
    pub fn SetHadNoMatchedProperties(&self) {
        self.had_no_matched_properties_.set(true);
    }
    pub fn SetConditionallyAffectsAnimations(&self) {
        self.conditionally_affects_animations_.set(true);
    }
    pub fn AffectsCompositorSnapshots(&self) -> bool {
        self.affects_compositor_snapshots_.get()
    }
    pub fn SetAffectsCompositorSnapshots(&self) {
        self.affects_compositor_snapshots_.set(true);
    }
    pub fn RejectedLegacyOverlapping(&self) -> bool {
        self.rejected_legacy_overlapping_.get()
    }
    pub fn SetRejectedLegacyOverlapping(&self) {
        self.rejected_legacy_overlapping_.set(true);
    }
    pub fn InvalidateLengthConversionData(&self) {
        self.css_to_length_conversion_data_dirty_.set(true);
    }
    pub fn SetHasTreeScopedReference(&self) {
        self.has_tree_scoped_reference_.set(true);
    }
    pub fn HasTreeScopedReference(&self) -> bool {
        self.has_tree_scoped_reference_.get()
    }
    pub fn SetHasUnsupportedGuaranteedInvalid(&self) {
        self.has_unsupported_guaranteed_invalid_.set(true);
    }
    pub fn HasUnsupportedGuaranteedInvalid(&self) -> bool {
        self.has_unsupported_guaranteed_invalid_.get()
    }
    // cpp: style_resolver_state.h NearestSizeContainer (from the
    // StyleRecalcContext). Container queries find the container through the
    // flat tree instead (ContainerQueryEvaluator).
    pub fn NearestSizeContainer(&self) -> Option<Rc<ElementResolveContext>> {
        None
    }
    pub fn GetPseudoId(&self) -> PseudoId {
        self.pseudo_id_
    }
}
