// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Element state is independent of the invalidation flags. A change schedules
//! work, while the selector checks the live value at match time.
//! Blink selector_checker.cc, CheckPseudoClass and Element::PseudoStateChanged.
use super::{ImageFallbackPart, StyleDocumentInfo, StyleFocus, StyleImageResource};
use crate::values::*;
use foundation::Persistent;
use layout_style::style::computed_style::ComputedStyle;
use std::sync::Arc;
use style_parser::svg_length_parser::{SVGMarkerLengthInputs, SVGRegionLengthInputs};
use style_parser::{css_value::ValueRef, property_parser::PropertyParseError};

/// Read-only node facts borrowed for one query. No arena or mutation API.
pub type StyleNode<'a> = &'a dyn IStyleNode;
mod data;
pub use data::StyleNodeData;

pub trait IStyleNode {
    fn Id(&self) -> u64;
    fn Type(&self) -> DOMNodeType;
    fn Namespace(&self) -> DOMNamespace;
    fn TagQName(&self) -> &foundation::QualifiedName;
    fn Name(&self) -> &str;
    fn Data(&self) -> &str;
    fn Attributes(&self) -> &[DOMAttribute];
    fn AttributesWithoutUpdate(&self) -> &[DOMAttribute];
    fn IsFinishedParsingChildren(&self) -> bool;
    fn IsStyleElement(&self) -> bool;
    fn InputType(&self) -> Option<DOMInputType>;
    fn VTTLanguage(&self) -> foundation::AtomicString;
    fn InlineStyle(&self) -> cssom::CSSInlineStyle;
    fn StyleAttributeIsDirty(&self) -> bool;
    fn SVGMarkerLengthInputs(&self) -> Arc<SVGMarkerLengthInputs>;
    fn SVGRegionLengthInputs(&self) -> Option<Arc<SVGRegionLengthInputs>>;
    fn FindAttribute(&self, name: &str) -> Option<&DOMAttribute>;
    fn FindAttributeWithoutUpdate(&self, name: &str) -> Option<&DOMAttribute>;
    fn AttributeValueUTF16(&self, name: &str) -> Option<SharedUTF16>;
    fn AttributeValueUTF16Slice(&self, name: &str) -> Option<&[u16]>;
    fn IsHTMLElement(&self, name: &str) -> bool;
    fn IsElement(&self, name: &str, ns: DOMNamespace) -> bool;
    fn SelectorFilterRevisions(&self) -> (u64, u64);
    fn ResourceInvalidatedStyle(&self) -> Option<&ResolvedNodeStyle>;
}

impl IStyleNode for StyleNodeData {
    fn Id(&self) -> u64 {
        self.id
    }
    fn Type(&self) -> DOMNodeType {
        self.node_type
    }
    fn Namespace(&self) -> DOMNamespace {
        self.namespace
    }
    fn TagQName(&self) -> &foundation::QualifiedName {
        &self.tag
    }
    fn Name(&self) -> &str {
        &self.name
    }
    fn Data(&self) -> &str {
        &self.data
    }
    fn Attributes(&self) -> &[DOMAttribute] {
        &self.attributes
    }
    fn AttributesWithoutUpdate(&self) -> &[DOMAttribute] {
        &self.attributes
    }
    fn IsFinishedParsingChildren(&self) -> bool {
        true
    }
    fn IsStyleElement(&self) -> bool {
        self.IsElement("style", DOMNamespace::kHTML) || self.IsElement("style", DOMNamespace::kSVG)
    }
    fn InputType(&self) -> Option<DOMInputType> {
        self.input_type
    }
    fn VTTLanguage(&self) -> foundation::AtomicString {
        Default::default()
    }
    fn InlineStyle(&self) -> cssom::CSSInlineStyle {
        self.inline_style()
    }
    fn StyleAttributeIsDirty(&self) -> bool {
        false
    }
    fn SVGMarkerLengthInputs(&self) -> Arc<SVGMarkerLengthInputs> {
        self.marker_lengths()
    }
    fn SVGRegionLengthInputs(&self) -> Option<Arc<SVGRegionLengthInputs>> {
        self.region_lengths()
    }
    fn FindAttribute(&self, name: &str) -> Option<&DOMAttribute> {
        self.attributes.iter().find(|attr| attr.local_name == name)
    }
    fn FindAttributeWithoutUpdate(&self, name: &str) -> Option<&DOMAttribute> {
        self.attributes.iter().find(|attr| attr.local_name == name)
    }
    fn AttributeValueUTF16(&self, name: &str) -> Option<SharedUTF16> {
        self.value(name).cloned()
    }
    fn AttributeValueUTF16Slice(&self, name: &str) -> Option<&[u16]> {
        self.value(name).map(AsRef::as_ref)
    }
    fn IsHTMLElement(&self, name: &str) -> bool {
        self.IsElement(name, DOMNamespace::kHTML)
    }
    fn IsElement(&self, name: &str, ns: DOMNamespace) -> bool {
        self.node_type == DOMNodeType::kElement && self.namespace == ns && self.name == name
    }
    fn SelectorFilterRevisions(&self) -> (u64, u64) {
        (u64::MAX, u64::MAX)
    }
    fn ResourceInvalidatedStyle(&self) -> Option<&ResolvedNodeStyle> {
        None
    }
}

/// Lazy state projections for a multi-scope host. Single-scope documents
/// can instead supply their own StyleNodeData and StyleNodeFlags.
// Kept: Element selector state delegate, impl in dom_node
pub trait IStyleNodeState {
    fn ReadDocumentInfo(&self, index: usize) -> StyleDocumentInfo<'_>;
    fn ReadOptionStyle(&self, i: usize) -> Option<std::cell::Ref<'_, Persistent<ComputedStyle>>>;
    fn ReadPictureSource(&self, index: usize) -> Option<StyleNode<'_>>;
    fn ReadSelectPart(&self, i: usize) -> Option<DOMSelectUAPartKind>;
    fn ReadState(&self, i: usize, state: StyleNodeState) -> bool;
    fn ReadPendingSheet(&self, id: u64) -> bool;
    fn ReadDisplayLock(&self, index: usize) -> bool;
    fn ReadArenaId(&self) -> u64;
    fn ReadResolvedStyleResourcesFor(&self, i: usize) -> &ResolvedStyleResources;
    fn ReadStyleImageFor(&self, source: &str) -> StyleImageResource<'_>;
    fn ReadFocusForStyle(&self) -> StyleFocus;
    fn ReadCachedDirectionality(&self, i: usize) -> foundation::TextDirection;
    fn ReadDirectionalityPresentationalHint(&self, i: usize) -> Option<foundation::TextDirection>;
    fn ReadCustomElementState(&self, i: usize) -> crate::values::CustomElementState;
    fn ReadElementInternalsHasState(&self, i: usize, name: &str) -> bool;
    fn ReadPartNamesMap(&self, i: usize) -> Option<&DOMPartNamesMap>;
    fn ReadPseudoElementFacts(&self, i: usize) -> Option<DOMPseudoElementFacts>;
    fn ReadShadowPseudoId(&self, i: usize) -> Option<&str>;
    fn ReadShadowRootMode(&self, i: usize) -> Option<DOMShadowRootMode>;
    fn ReadAnimationStyles(&self, id: u64) -> &StyleSamples;
    fn ReadTransitionStyles(&self, id: u64) -> &StyleSamples;
    fn ReadAnimationPropertyFlags(&self, id: u64) -> (bool, bool);
    fn ReadStyleTreeScope(
        &self,
        i: usize,
    ) -> Option<std::rc::Rc<foundation::Persistent<style_values::TreeScope>>>;
    fn ReadCharacterDataUTF16Slice(&self, i: usize) -> &[u16];
    fn ReadBackgroundAttributeImage(
        &self,
        i: usize,
    ) -> Result<Option<ValueRef>, PropertyParseError>;
    fn ReadImageFallbackPart(&self, i: usize) -> Option<ImageFallbackPart>;
    fn ReadImageAltTextForStyle(&self, i: usize) -> foundation::String;
    fn ReadDateTimeStyleData(&self, i: usize) -> Option<&DateTimeStyleData>;
    fn ReadSelectIsMultiple(&self, i: usize) -> bool;
    fn ReadIsDataListForStyle(&self, i: usize) -> bool;
    fn ReadTreeScopeContainsMultipleElementsWithId(&self, i: usize, id: &str) -> bool;
}

/// Live facts used by selectors and style adjustment. The same state can
/// change without any corresponding change to the element's attributes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum StyleNodeState {
    CustomStyleCallbacks,
    Target,
    PictureInPicture,
    HasInterest,
    ColorPopupOpen,
    Checked,
    Autofilled,
    AutofillPreview,
    InRange,
    OutOfRange,
    HasDataList,
    DisabledFormControl,
    Optional,
    Required,
    DefaultControl,
    Disabled,
    Enabled,
    SupportsValidity,
    Valid,
    ContainsInput,
    Filtered,
    MultiSelectFocused,
    Selected,
    SelectPopupVisible,
    MenuList,
    Indeterminate,
    InnerEditorVisible,
    PlaceholderVisible,
    Buffering,
    Stalled,
    Media,
    CueBackground,
    Vtt,
    Muted,
    Paused,
    Seeking,
    HasTrack,
    PastCue,
    SelectedMarker,
    ContainsFullscreen,
    Modal,
    Fullscreen,
    FocusWithin,
    DialogInTopLayer,
    Active,
    Focus,
    Hover,
    TopLayer,
    Dragged,
    Popover,
    PopoverInTopLayer,
    PopoverOpen,
    Editable,
    HasInternals,
    DirectionAuto,
    Slot,
    Connected,
    InTreeScope,
    InHTMLDocument,
    UserValid,
    ImageFallback,
    LifecycleDirty,
    RenderBlocked,
    UserInvalid,
}

const _: () = assert!((StyleNodeState::UserInvalid as u8) < u64::BITS as u8);

/// Compact storage for embedders that already maintain element state.
/// Native documents keep state in the owning DOM subsystems.
#[derive(Clone, Copy)]
pub struct StyleNodeFlags(u64);

impl Default for StyleNodeFlags {
    fn default() -> Self {
        // A standalone tree is a single connected HTML scope unless the
        // embedder supplies different facts for an individual node.
        use StyleNodeState::*;
        Self((1 << Connected as u8) | (1 << InTreeScope as u8) | (1 << InHTMLDocument as u8))
    }
}

impl StyleNodeFlags {
    pub fn Set(&mut self, state: StyleNodeState, present: bool) {
        let mask = 1 << state as u8;
        if present {
            self.0 |= mask;
        } else {
            self.0 &= !mask;
        }
    }
    pub fn Has(self, state: StyleNodeState) -> bool {
        self.0 & (1 << state as u8) != 0
    }
}

#[derive(Clone, Copy)]
enum StateSource<'a> {
    Live(&'a dyn IStyleNodeState, usize),
    Document(&'a super::StyleDocumentContext, usize, StyleNodeFlags),
    Stored(StyleNodeFlags, &'a [u16], &'a ResolvedStyleResources),
}

/// All borrows end before SetComputedStyle. Read only the states requested
/// by the current selector, including expensive validity and range tests.
#[derive(Clone, Copy)]
pub struct StyleNodeView<'a> {
    pub node: StyleNode<'a>,
    pub style: Option<&'a ResolvedNodeStyle>,
    state: StateSource<'a>,
}

impl<'a> StyleNodeView<'a> {
    #[inline]
    pub fn from_node(
        node: StyleNode<'a>,
        style: Option<&'a ResolvedNodeStyle>,
        document: &'a dyn IStyleNodeState,
        index: usize,
    ) -> Self {
        Self {
            node,
            style,
            state: StateSource::Live(document, index),
        }
    }

    pub(super) fn document_node(
        context: &'a super::StyleDocumentContext,
        node: &'a StyleNodeData,
        style: Option<&'a ResolvedNodeStyle>,
        count: usize,
        flags: StyleNodeFlags,
    ) -> Self {
        Self {
            node: node,
            style,
            state: StateSource::Document(context, count, flags),
        }
    }

    /// Metadata belongs to the document node. No tree access escapes this view.
    #[inline]
    pub fn DocumentInfo(self) -> super::StyleDocumentInfo<'a> {
        match self.state {
            StateSource::Live(doc, index) => doc.ReadDocumentInfo(index),
            StateSource::Document(context, count, _) => context.info(self.node.Id(), count),
            StateSource::Stored(..) => panic!("expected the document node"),
        }
    }

    pub fn new(
        node: &'a StyleNodeData,
        style: Option<&'a ResolvedNodeStyle>,
        flags: StyleNodeFlags,
        text: &'a [u16],
        resources: &'a ResolvedStyleResources,
    ) -> Self {
        Self {
            node: node,
            style,
            state: StateSource::Stored(flags, text, resources),
        }
    }

    pub fn Resources(self) -> &'a ResolvedStyleResources {
        match self.state {
            StateSource::Live(doc, index) => doc.ReadResolvedStyleResourcesFor(index),
            StateSource::Stored(_, _, resources) => resources,
            StateSource::Document(context, ..) => &context.no_resources,
        }
    }

    pub fn Image(self, source: &str) -> super::StyleImageResource<'a> {
        match self.state {
            StateSource::Live(doc, _) => doc.ReadStyleImageFor(source),
            StateSource::Stored(..) | StateSource::Document(..) => {
                super::StyleImageResource::Missing
            }
        }
    }

    pub fn FocusForStyle(self) -> super::StyleFocus {
        match self.state {
            StateSource::Live(doc, _) => doc.ReadFocusForStyle(),
            StateSource::Stored(..) | StateSource::Document(..) => Default::default(),
        }
    }

    // Style callbacks use stable handles. A live view already knows its
    // arena, so projecting a handle needs no further tree lookup.
    #[inline]
    pub(super) fn handle(&self, host: &super::StyleDocument) -> crate::Node {
        crate::Node {
            arena_id: match self.state {
                StateSource::Live(document, _) => document.ReadArenaId(),
                StateSource::Stored(..) | StateSource::Document(..) => {
                    host.Query(host.Root()).DocumentInfo().handle.ArenaId()
                }
            },
            node_id: self.node.Id(),
        }
    }

    #[inline]
    pub fn SelectPartKind(&self) -> Option<DOMSelectUAPartKind> {
        match self.state {
            StateSource::Live(doc, i) => doc.ReadSelectPart(i),
            _ => None,
        }
    }

    /// The popup owns the option style. Borrow only for the duration of
    /// MenuListInnerElement::CustomStyleForLayoutObject.
    pub fn SelectOptionStyle(
        &self,
    ) -> Option<
        std::cell::Ref<
            'a,
            foundation::Persistent<layout_style::style::computed_style::ComputedStyle>,
        >,
    > {
        let StateSource::Live(doc, i) = self.state else {
            return None;
        };
        doc.ReadOptionStyle(i)
    }

    pub fn CachedDirectionality(&self) -> foundation::TextDirection {
        match self.state {
            StateSource::Live(document, index) => document.ReadCachedDirectionality(index),
            StateSource::Stored(..) | StateSource::Document(..) => foundation::TextDirection::kLtr,
        }
    }

    /// HTMLImageElement::source_ for presentation hints. Borrow only the
    /// selected source's style projection for the duration of this query.
    pub fn PictureSource(self) -> Option<StyleNode<'a>> {
        if !self.node.IsHTMLElement("img") {
            return None;
        }
        let StateSource::Live(document, index) = self.state else {
            return None;
        };
        document.ReadPictureSource(index)
    }

    #[inline]
    pub fn DirectionalityPresentationalHint(&self) -> Option<foundation::TextDirection> {
        match self.state {
            StateSource::Live(document, index) => {
                document.ReadDirectionalityPresentationalHint(index)
            }
            StateSource::Stored(..) | StateSource::Document(..) => None,
        }
    }

    #[inline]
    pub fn CustomElementState(&self) -> crate::values::CustomElementState {
        match self.state {
            StateSource::Live(document, index) => document.ReadCustomElementState(index),
            StateSource::Stored(..) | StateSource::Document(..) => {
                crate::values::CustomElementState::Uncustomized
            }
        }
    }

    #[inline]
    pub fn ElementInternalsHasState(&self, name: &str) -> bool {
        match self.state {
            StateSource::Live(document, index) => {
                document.ReadElementInternalsHasState(index, name)
            }
            StateSource::Stored(..) | StateSource::Document(..) => false,
        }
    }

    #[inline]
    pub fn PartNamesMap(&self) -> Option<&'a DOMPartNamesMap> {
        match self.state {
            StateSource::Live(document, index) => document.ReadPartNamesMap(index),
            StateSource::Stored(..) | StateSource::Document(..) => None,
        }
    }

    #[inline]
    pub fn PseudoElementFacts(&self) -> Option<DOMPseudoElementFacts> {
        match self.state {
            StateSource::Live(document, index) => document.ReadPseudoElementFacts(index),
            StateSource::Stored(..) | StateSource::Document(..) => None,
        }
    }

    #[inline]
    pub fn ShadowPseudoId(&self) -> Option<&'a str> {
        match self.state {
            StateSource::Live(document, index) => document.ReadShadowPseudoId(index),
            StateSource::Stored(..) | StateSource::Document(..) => None,
        }
    }

    #[inline]
    pub fn ShadowRootMode(&self) -> Option<DOMShadowRootMode> {
        match self.state {
            StateSource::Live(document, index) => document.ReadShadowRootMode(index),
            StateSource::Stored(..) | StateSource::Document(..) => None,
        }
    }

    #[inline]
    pub fn Has(&self, state: StyleNodeState) -> bool {
        match self.state {
            StateSource::Live(document, index) => document.ReadState(index, state),
            StateSource::Stored(flags, ..) | StateSource::Document(_, _, flags) => flags.Has(state),
        }
    }
}

// These inputs belong to the queried element. The underlying declaration
// maps stay with the animation owner, including across recalc retries.
pub type StyleSamples = std::collections::BTreeMap<u64, Vec<cssom::CSSDeclaration>>;
static EMPTY_SAMPLES: StyleSamples = StyleSamples::new();

impl<'a> StyleNodeView<'a> {
    pub fn AnimationStyles(self) -> &'a StyleSamples {
        match self.state {
            StateSource::Live(doc, _) => doc.ReadAnimationStyles(self.node.Id()),
            StateSource::Stored(..) | StateSource::Document(..) => &EMPTY_SAMPLES,
        }
    }

    pub fn TransitionStyles(self) -> &'a StyleSamples {
        match self.state {
            StateSource::Live(doc, _) => doc.ReadTransitionStyles(self.node.Id()),
            StateSource::Stored(..) | StateSource::Document(..) => &EMPTY_SAMPLES,
        }
    }

    pub fn AnimationPropertyFlags(self) -> (bool, bool) {
        match self.state {
            StateSource::Live(doc, _) => doc.ReadAnimationPropertyFlags(self.node.Id()),
            StateSource::Stored(..) | StateSource::Document(..) => (false, false),
        }
    }

    pub fn NeedsStyleSheetParsing(self) -> bool {
        matches!(self.state, StateSource::Live(doc, _) if doc.ReadPendingSheet(self.node.Id()))
    }

    /// The CSS tree scope identity is retained at its root. A document root
    /// and a single-scope embedder both use the null binding.
    pub fn StyleTreeScope(
        self,
    ) -> Option<std::rc::Rc<foundation::Persistent<style_values::TreeScope>>> {
        match self.state {
            StateSource::Live(doc, i) => doc.ReadStyleTreeScope(i),
            StateSource::Stored(..) | StateSource::Document(..) => None,
        }
    }
}
mod control;
mod invalidation;
