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
    UserValid,
    ImageFallback,
    UserInvalid,
}

const _: () = assert!((StyleNodeState::UserInvalid as u8) < u64::BITS as u8);

/// Compact storage for embedders that already maintain element state.
/// Native documents keep state in the owning DOM subsystems.
#[derive(Clone, Copy, Default)]
pub struct StyleNodeFlags(u64);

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
    Stored(StyleNodeFlags),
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

    pub fn new(
        node: &'a DOMNode,
        style: Option<&'a ResolvedNodeStyle>,
        flags: StyleNodeFlags,
    ) -> Self {
        Self {
            node: StyleNode(node),
            style,
            state: StateSource::Stored(flags),
        }
    }

    #[inline]
    pub fn Has(&self, state: StyleNodeState) -> bool {
        match self.state {
            StateSource::Live(document, index) => live_state(document, index, state),
            StateSource::Stored(flags) => flags.Has(state),
        }
    }
}

fn live_state(doc: &Document, i: usize, state: StyleNodeState) -> bool {
    use StyleNodeState::*;
    match state {
        CustomStyleCallbacks => doc.HasCustomStyleCallbacks(i) || doc.HasDateTimeEditCustomStyle(i),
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
        UserValid => doc.MatchesUserValidityPseudoClass(i, true),
        ImageFallback => doc.Node(i).HTMLImageUsesFallbackContent(),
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
            StateSource::Stored(_) => &EMPTY_SAMPLES,
        }
    }

    pub fn TransitionStyles(self) -> &'a StyleSamples {
        match self.state {
            StateSource::Live(doc, _) => doc.TransitionStyles(self.node.Id()),
            StateSource::Stored(_) => &EMPTY_SAMPLES,
        }
    }

    pub fn AnimationPropertyFlags(self) -> (bool, bool) {
        match self.state {
            StateSource::Live(doc, _) => doc.AnimationPropertyFlags(self.node.Id()),
            StateSource::Stored(_) => (false, false),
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
            StateSource::Stored(_) => None,
        }
    }
}
