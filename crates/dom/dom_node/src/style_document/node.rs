// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Element state is independent of the invalidation flags. A change schedules
//! work, while the selector checks the live value at match time.
//! Blink selector_checker.cc, CheckPseudoClass and Element::PseudoStateChanged.
use crate::{persistent_document::*, Document};
use std::sync::Arc;
use style_parser::svg_length_parser::{SVGMarkerLengthInputs, SVGRegionLengthInputs};

/// Style's borrowed projection. It deliberately exposes no arena, navigation,
/// layout slots, rare data, or general node mutation.
#[derive(Clone, Copy)]
pub struct StyleNode<'a>(&'a DOMNode);

impl<'a> StyleNode<'a> {
    #[inline]
    pub fn Id(self) -> u64 {
        self.0.Id()
    }
    #[inline]
    pub fn Type(self) -> DOMNodeType {
        self.0.Type()
    }
    #[inline]
    pub fn Namespace(self) -> DOMNamespace {
        self.0.Namespace()
    }
    #[inline]
    pub fn TagQName(self) -> &'a foundation::QualifiedName {
        self.0.TagQName()
    }
    #[inline]
    pub fn Name(self) -> &'a str {
        self.0.Name()
    }
    #[inline]
    pub fn Data(self) -> &'a str {
        self.0.Data()
    }
    #[inline]
    pub fn Attributes(self) -> &'a [DOMAttribute] {
        self.0.Attributes()
    }
    #[inline]
    pub fn AttributesWithoutUpdate(self) -> &'a [DOMAttribute] {
        self.0.AttributesWithoutUpdate()
    }
    #[inline]
    pub fn IsFinishedParsingChildren(self) -> bool {
        self.0.IsFinishedParsingChildren()
    }
    #[inline]
    pub fn IsStyleElement(self) -> bool {
        self.0.IsStyleElement()
    }
    #[inline]
    pub fn InputType(self) -> Option<DOMInputType> {
        self.0.InputType()
    }
    #[inline]
    pub fn VTTLanguage(self) -> foundation::AtomicString {
        self.0.VTTLanguage()
    }
    #[inline]
    pub fn InlineStyle(self) -> cssom::CSSInlineStyle {
        self.0.InlineStyle()
    }
    #[inline]
    pub fn StyleAttributeIsDirty(self) -> bool {
        self.0.StyleAttributeIsDirty()
    }
    #[inline]
    pub fn SVGMarkerLengthInputs(self) -> Arc<SVGMarkerLengthInputs> {
        self.0.SVGMarkerLengthInputs()
    }
    #[inline]
    pub fn SVGRegionLengthInputs(self) -> Option<Arc<SVGRegionLengthInputs>> {
        self.0.SVGRegionLengthInputs()
    }
    #[inline]
    pub fn NeedsStyleRecalc(self) -> bool {
        self.0.NeedsStyleRecalc()
    }
    #[inline]
    pub fn ChildNeedsStyleRecalc(self) -> bool {
        self.0.ChildNeedsStyleRecalc()
    }
    #[inline]
    pub fn IsDirtyForStyleRecalc(self) -> bool {
        self.0.IsDirtyForStyleRecalc()
    }
    #[inline]
    pub fn MarkStyleRecalc(self) {
        self.0.MarkStyleRecalc()
    }
    #[inline]
    pub fn MarkChildNeedsStyleRecalc(self) {
        self.0.MarkChildNeedsStyleRecalc()
    }
    #[inline]
    pub fn ClearStyleRecalcFlags(self) {
        self.0.ClearStyleRecalcFlags()
    }
    #[inline]
    pub fn FindAttribute(self, name: &str) -> Option<&'a DOMAttribute> {
        self.0.FindAttribute(name)
    }
    #[inline]
    pub fn FindAttributeWithoutUpdate(self, name: &str) -> Option<&'a DOMAttribute> {
        self.0.FindAttributeWithoutUpdate(name)
    }
    #[inline]
    pub fn AttributeValueUTF16(self, name: &str) -> Option<SharedUTF16> {
        self.0.AttributeValueUTF16(name)
    }
    #[inline]
    pub fn AttributeValueUTF16Slice(self, name: &str) -> Option<&'a [u16]> {
        self.0.AttributeValueUTF16Slice(name)
    }
    #[inline]
    pub fn SynchronizeAttribute(self, name: &str) {
        self.0.SynchronizeAttribute(name)
    }
    #[inline]
    pub fn IsHTMLElement(self, name: &str) -> bool {
        self.0.IsHTMLElement(name)
    }
    #[inline]
    pub fn IsElement(self, name: &str, ns: DOMNamespace) -> bool {
        self.0.IsElement(name, ns)
    }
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
    Live(&'a Document, usize),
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
    pub(super) fn from_document(document: &'a Document, index: usize) -> Self {
        Self {
            node: StyleNode(document.Node(index)),
            style: document.ResolvedStyleFor(index),
            state: StateSource::Live(document, index),
        }
    }

    pub(super) fn document_node(
        context: &'a super::StyleDocumentContext,
        node: &'a DOMNode,
        style: Option<&'a ResolvedNodeStyle>,
        count: usize,
        flags: StyleNodeFlags,
    ) -> Self {
        Self {
            node: StyleNode(node),
            style,
            state: StateSource::Document(context, count, flags),
        }
    }

    /// Metadata belongs to the document node. No tree access escapes this view.
    #[inline]
    pub fn DocumentInfo(self) -> super::StyleDocumentInfo<'a> {
        match self.state {
            StateSource::Live(doc, index) => {
                assert_eq!(index, doc.Root(), "expected the document node");
                super::StyleDocumentInfo {
                    handle: doc.RootHandle(),
                    node_count: doc.NodeCount(),
                    mode: doc.GetCompatibilityMode(),
                    settings: doc.StyleSettings(),
                    versions: &doc.tree_versions,
                    caches: &doc.style_caches,
                }
            }
            StateSource::Document(context, count, _) => context.info(self.node.0, count),
            StateSource::Stored(..) => panic!("expected the document node"),
        }
    }

    pub fn new(
        node: &'a DOMNode,
        style: Option<&'a ResolvedNodeStyle>,
        flags: StyleNodeFlags,
        text: &'a [u16],
        resources: &'a ResolvedStyleResources,
    ) -> Self {
        Self {
            node: StyleNode(node),
            style,
            state: StateSource::Stored(flags, text, resources),
        }
    }

    /// Like the recalc bits, this dependency is monotonic during matching.
    pub fn RecordScrollbarFontDependency(self) {
        if let StateSource::Live(doc, index) = self.state {
            doc.SetScrollbarPseudoElementStylesDependOnFontMetrics(index, true);
        }
    }

    pub fn Resources(self) -> &'a ResolvedStyleResources {
        match self.state {
            StateSource::Live(doc, index) => doc.ResolvedStyleResourcesFor(index),
            StateSource::Stored(_, _, resources) => resources,
            StateSource::Document(context, ..) => &context.no_resources,
        }
    }

    pub fn Image(self, source: &str) -> super::StyleImageResource<'a> {
        match self.state {
            StateSource::Live(doc, _) => doc.StyleImageFor(source),
            StateSource::Stored(..) | StateSource::Document(..) => {
                super::StyleImageResource::Missing
            }
        }
    }

    pub fn FocusForStyle(self) -> super::StyleFocus {
        match self.state {
            StateSource::Live(doc, _) => doc.FocusForStyle(),
            StateSource::Stored(..) | StateSource::Document(..) => Default::default(),
        }
    }

    // Style callbacks use stable handles. A live view already knows its
    // arena, so projecting a handle needs no second virtual call.
    #[inline]
    pub(super) fn handle(&self, host: &super::StyleDocument) -> crate::Node {
        crate::Node {
            arena_id: match self.state {
                StateSource::Live(document, _) => document.ArenaId(),
                StateSource::Stored(..) | StateSource::Document(..) => {
                    host.Query(host.Root()).DocumentInfo().handle.ArenaId()
                }
            },
            node_id: self.node.Id(),
        }
    }

    #[inline]
    pub fn SelectUAPart(&self) -> Option<(usize, DOMSelectUAPartKind)> {
        self.node.0.SelectUAPart()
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
        Some(self.node.0.SelectOptionStyleOwner()?.borrow())
    }

    pub fn SelectSupportsBaseAppearance(&self, appearance: foundation::AppearanceValue) -> bool {
        matches!(self.state, StateSource::Live(doc, i) if doc.SelectSupportsBaseAppearance(i, appearance))
    }

    pub fn DataListSupportsBaseAppearance(&self, appearance: foundation::AppearanceValue) -> bool {
        matches!(self.state, StateSource::Live(doc, i) if doc.DataListSupportsBaseAppearance(i, appearance))
    }

    pub fn CachedDirectionality(&self) -> foundation::TextDirection {
        match self.state {
            StateSource::Live(document, index) => document.CachedDirectionality(index),
            StateSource::Stored(..) | StateSource::Document(..) => foundation::TextDirection::kLtr,
        }
    }

    #[inline]
    pub fn DirectionalityPresentationalHint(&self) -> Option<foundation::TextDirection> {
        match self.state {
            StateSource::Live(document, index) => document.DirectionalityPresentationalHint(index),
            StateSource::Stored(..) | StateSource::Document(..) => None,
        }
    }

    #[inline]
    pub fn CustomElementState(&self) -> crate::custom_elements::CustomElementState {
        match self.state {
            StateSource::Live(document, index) => document.CustomElementState(index),
            StateSource::Stored(..) | StateSource::Document(..) => {
                crate::custom_elements::CustomElementState::Uncustomized
            }
        }
    }

    #[inline]
    pub fn ElementInternalsHasState(&self, name: &str) -> bool {
        match self.state {
            StateSource::Live(document, index) => document.ElementInternalsHasState(index, name),
            StateSource::Stored(..) | StateSource::Document(..) => false,
        }
    }

    #[inline]
    pub fn PartNamesMap(&self) -> Option<&'a DOMPartNamesMap> {
        match self.state {
            StateSource::Live(document, index) => document.PartNamesMap(index),
            StateSource::Stored(..) | StateSource::Document(..) => None,
        }
    }

    #[inline]
    pub fn PseudoElementFacts(&self) -> Option<DOMPseudoElementFacts> {
        match self.state {
            StateSource::Live(document, index) => document.PseudoElementFacts(index),
            StateSource::Stored(..) | StateSource::Document(..) => None,
        }
    }

    #[inline]
    pub fn ShadowPseudoId(&self) -> Option<&'a str> {
        match self.state {
            StateSource::Live(document, index) => document.ShadowPseudoId(index),
            StateSource::Stored(..) | StateSource::Document(..) => None,
        }
    }

    #[inline]
    pub fn ShadowRootMode(&self) -> Option<DOMShadowRootMode> {
        match self.state {
            StateSource::Live(document, index) => document.ShadowRootMode(index),
            StateSource::Stored(..) | StateSource::Document(..) => None,
        }
    }

    #[inline]
    pub fn Has(&self, state: StyleNodeState) -> bool {
        match self.state {
            StateSource::Live(document, index) => live_state(document, index, state),
            StateSource::Stored(flags, ..) | StateSource::Document(_, _, flags) => flags.Has(state),
        }
    }
}

fn live_state(doc: &Document, i: usize, state: StyleNodeState) -> bool {
    use StyleNodeState::*;
    match state {
        CustomStyleCallbacks => doc.HasCustomStyleCallbacks(i) || doc.HasDateTimeEditCustomStyle(i),
        Target => doc.CssTarget() == Some(i),
        PictureInPicture => doc.PictureInPictureState().element.get() == Some(doc.NodeHandle(i)),
        HasInterest => doc
            .PopupLifecycleState()
            .interest_invokers
            .get(&doc.Node(i).Id())
            .is_some_and(|data| data.state != dom_values::popup_types::InterestState::NoInterest),
        ColorPopupOpen => doc.ColorInputHasOpenedPopup(i),
        Checked => doc.ControlChecked(i),
        Autofilled => doc.AutofillState(i) == DOMAutofillState::kAutofilled,
        AutofillPreview => doc.AutofillState(i) == DOMAutofillState::kPreviewed,
        InRange => doc.ControlIsInRange(i),
        OutOfRange => doc.ControlIsOutOfRange(i),
        HasDataList => doc.InputHasDataList(i),
        DisabledFormControl => doc.IsDisabledFormControl(i),
        Optional => doc.IsOptionalFormControl(i),
        Required => doc.IsRequiredFormControl(i),
        DefaultControl => doc.MatchesDefaultPseudoClass(i),
        Disabled => doc.MatchesDisabledPseudoClass(i),
        Enabled => doc.MatchesEnabledPseudoClass(i),
        SupportsValidity => doc.MatchesValidityPseudoClasses(i),
        Valid => doc.IsValidElementForStyle(i),
        ContainsInput => doc.NumDescendantInputs(i) > 0,
        Filtered => doc.OptionIsFiltered(i),
        MultiSelectFocused => doc.OptionMultiSelectFocused(i),
        Selected => doc.OptionSelected(i),
        SelectPopupVisible => doc.SelectPopupIsVisible(i),
        MenuList => doc.SelectUsesMenuList(i),
        Indeterminate => doc.ShouldAppearIndeterminate(i),
        InnerEditorVisible => doc.TextControlInnerEditorIsVisible(i),
        PlaceholderVisible => doc.TextControlPlaceholderIsVisible(i),
        Buffering => doc.IsMediaElement(i) && doc.MediaMatchesBufferingPseudo(i),
        Stalled => doc.IsMediaElement(i) && doc.MediaMatchesStalledPseudo(i),
        Media => doc.IsMediaElement(i),
        CueBackground => doc.IsVTTCueBackgroundBox(i),
        Vtt => doc.IsVTTElement(i),
        Muted => doc.IsMediaElement(i) && doc.MediaMuted(i),
        Paused => doc.IsMediaElement(i) && doc.MediaElementState(i).paused.get(),
        Seeking => doc.IsMediaElement(i) && doc.MediaElementState(i).seeking.get(),
        HasTrack => doc.VTTHasTrack(i),
        PastCue => doc.VTTIsPastNode(i),
        SelectedMarker => doc.ScrollMarkerIsSelected(i),
        ContainsFullscreen => doc.ContainsFullscreenElement(i),
        Modal => doc.DialogIsModal(i),
        Fullscreen => doc.FullscreenFlag(i),
        FocusWithin => doc.HasElementFocusWithin(i),
        DialogInTopLayer => doc.IsDialogInTopLayer(i),
        Active => doc.IsElementActive(i),
        Focus => doc.IsElementFocused(i),
        Hover => doc.IsElementHovered(i),
        TopLayer => doc.IsInTopLayer(i),
        Dragged => doc.IsNodeDragged(i),
        Popover => doc.IsPopover(i),
        PopoverInTopLayer => doc.IsPopoverInTopLayer(i),
        PopoverOpen => doc.PopoverOpen(i),
        Editable => dom_values::editable::IsEditable(
            &DOMEditableFacts(doc),
            doc.Node(i).Id(),
            dom_values::editable::EditableFeatures::default(),
        ),
        HasInternals => doc.DidAttachElementInternals(i),
        DirectionAuto => doc.HasDirectionAuto(i),
        Slot => doc.IsSlotSupportingAssignment(i),
        Connected => doc.IsConnectedToDocument(i),
        InTreeScope => doc.IsInTreeScope(i),
        InHTMLDocument => doc.IsInHTMLDocument(i),
        UserValid => doc.MatchesUserValidityPseudoClass(i, true),
        ImageFallback => doc.Node(i).HTMLImageUsesFallbackContent(),
        LifecycleDirty => {
            i == doc.Root()
                && (doc.Lifecycle().GetState()
                    < crate::document_lifecycle::LifecycleState::StyleClean
                    || doc.NeedsSVGUseInstanceUpdate())
        }
        RenderBlocked => {
            i == doc.Root()
                && !doc.RenderingHasBegun()
                && doc.GetRenderBlockingResourceManager().is_some()
        }
        UserInvalid => doc.MatchesUserValidityPseudoClass(i, false),
    }
}

// These inputs belong to the queried element. The underlying declaration
// maps stay with the animation owner, including across recalc retries.
type StyleSamples = std::collections::BTreeMap<u64, Vec<cssom::CSSDeclaration>>;
static EMPTY_SAMPLES: StyleSamples = StyleSamples::new();

impl<'a> StyleNodeView<'a> {
    pub fn AnimationStyles(self) -> &'a StyleSamples {
        match self.state {
            StateSource::Live(doc, _) => doc.AnimationStyles(self.node.Id()),
            StateSource::Stored(..) | StateSource::Document(..) => &EMPTY_SAMPLES,
        }
    }

    pub fn TransitionStyles(self) -> &'a StyleSamples {
        match self.state {
            StateSource::Live(doc, _) => doc.TransitionStyles(self.node.Id()),
            StateSource::Stored(..) | StateSource::Document(..) => &EMPTY_SAMPLES,
        }
    }

    pub fn AnimationPropertyFlags(self) -> (bool, bool) {
        match self.state {
            StateSource::Live(doc, _) => doc.AnimationPropertyFlags(self.node.Id()),
            StateSource::Stored(..) | StateSource::Document(..) => (false, false),
        }
    }

    pub fn VisitVTTStyleSheets(self, visitor: &mut dyn FnMut(&std::rc::Rc<cssom::CSSStyleSheet>)) {
        if let StateSource::Live(doc, i) = self.state {
            doc.VisitVTTStyleSheets(i, visitor);
        }
    }

    pub fn NeedsStyleSheetParsing(self) -> bool {
        matches!(self.state, StateSource::Live(doc, _) if doc.NeedsStyleSheetParsing(self.node.Id()))
    }

    /// The CSS tree scope identity is retained at its root. A document root
    /// and a single-scope embedder both use the null binding.
    pub fn StyleTreeScope(
        self,
    ) -> Option<std::rc::Rc<foundation::Persistent<style_values::TreeScope>>> {
        match self.state {
            StateSource::Live(doc, i) => doc.StyleTreeScope(i),
            StateSource::Stored(..) | StateSource::Document(..) => None,
        }
    }
}
mod control;
mod invalidation;
