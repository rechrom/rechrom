//! Project live node data only when requested by a selector.
use super::*;
use crate::persistent_document::*;
use std::sync::Arc;
use style_parser::{
    css_value::ValueRef,
    property_parser::PropertyParseError,
    svg_length_parser::{SVGMarkerLengthInputs, SVGRegionLengthInputs},
};

impl IStyleNode for DOMNode {
    fn Id(&self) -> u64 {
        DOMNode::Id(self)
    }
    fn Type(&self) -> DOMNodeType {
        DOMNode::Type(self)
    }
    fn Namespace(&self) -> DOMNamespace {
        DOMNode::Namespace(self)
    }
    fn TagQName(&self) -> &foundation::QualifiedName {
        DOMNode::TagQName(self)
    }
    fn Name(&self) -> &str {
        DOMNode::Name(self)
    }
    fn Data(&self) -> &str {
        DOMNode::Data(self)
    }
    fn Attributes(&self) -> &[DOMAttribute] {
        DOMNode::Attributes(self)
    }
    fn AttributesWithoutUpdate(&self) -> &[DOMAttribute] {
        DOMNode::AttributesWithoutUpdate(self)
    }
    fn IsFinishedParsingChildren(&self) -> bool {
        DOMNode::IsFinishedParsingChildren(self)
    }
    fn IsStyleElement(&self) -> bool {
        DOMNode::IsStyleElement(self)
    }
    fn InputType(&self) -> Option<DOMInputType> {
        DOMNode::InputType(self)
    }
    fn VTTLanguage(&self) -> foundation::AtomicString {
        DOMNode::VTTLanguage(self)
    }
    fn InlineStyle(&self) -> cssom::CSSInlineStyle {
        DOMNode::InlineStyle(self)
    }
    fn StyleAttributeIsDirty(&self) -> bool {
        DOMNode::StyleAttributeIsDirty(self)
    }
    fn SVGMarkerLengthInputs(&self) -> Arc<SVGMarkerLengthInputs> {
        DOMNode::SVGMarkerLengthInputs(self)
    }
    fn SVGRegionLengthInputs(&self) -> Option<Arc<SVGRegionLengthInputs>> {
        DOMNode::SVGRegionLengthInputs(self)
    }
    fn FindAttribute(&self, name: &str) -> Option<&DOMAttribute> {
        DOMNode::FindAttribute(self, name)
    }
    fn FindAttributeWithoutUpdate(&self, name: &str) -> Option<&DOMAttribute> {
        DOMNode::FindAttributeWithoutUpdate(self, name)
    }
    fn AttributeValueUTF16(&self, name: &str) -> Option<SharedUTF16> {
        DOMNode::AttributeValueUTF16(self, name)
    }
    fn AttributeValueUTF16Slice(&self, name: &str) -> Option<&[u16]> {
        DOMNode::AttributeValueUTF16Slice(self, name)
    }
    fn IsHTMLElement(&self, name: &str) -> bool {
        DOMNode::IsHTMLElement(self, name)
    }
    fn IsElement(&self, name: &str, ns: DOMNamespace) -> bool {
        DOMNode::IsElement(self, name, ns)
    }
    fn SelectorFilterRevisions(&self) -> (u64, u64) {
        DOMNode::SelectorFilterRevisions(self)
    }
    fn ResourceInvalidatedStyle(&self) -> Option<&ResolvedNodeStyle> {
        DOMNode::ResourceInvalidatedStyle(self)
    }
}

impl IStyleNodeState for Document {
    fn ReadDocumentInfo(&self, index: usize) -> StyleDocumentInfo<'_> {
        assert_eq!(index, self.Root(), "expected the document node");
        StyleDocumentInfo::new(
            self.RootHandle(),
            self.NodeCount(),
            self.HasMediaElementsForStyle(),
            self.HasFullscreenElements(),
            self.GetCompatibilityMode(),
            self.StyleSettings(),
            &self.style_caches,
            &self.tree_versions,
        )
    }
    fn ReadOptionStyle(&self, i: usize) -> Option<std::cell::Ref<'_, Persistent<ComputedStyle>>> {
        Some(self.Node(i).SelectOptionStyleOwner()?.borrow())
    }
    fn ReadPictureSource(&self, index: usize) -> Option<StyleNode<'_>> {
        let source = self.ResponsiveImageSelectionFor(index)?.source_element?;
        Some(self.Node(source.Index(self)?))
    }
    fn ReadSelectPart(&self, i: usize) -> Option<DOMSelectUAPartKind> {
        self.SelectUAPart(i).map(|(_, kind)| kind)
    }
    fn ReadState(&self, i: usize, state: StyleNodeState) -> bool {
        live_state(self, i, state)
    }
    fn ReadPendingSheet(&self, id: u64) -> bool {
        self.Query().NeedsStyleSheetParsing(id)
    }
    fn ReadDisplayLock(&self, index: usize) -> bool {
        self.Node(index).HasDisplayLockContext()
    }
    fn ReadArenaId(&self) -> u64 {
        self.ArenaId()
    }
    fn ReadResolvedStyleResourcesFor(&self, i: usize) -> &ResolvedStyleResources {
        self.ResolvedStyleResourcesFor(i)
    }
    fn ReadStyleImageFor(&self, source: &str) -> StyleImageResource<'_> {
        self.StyleImageFor(source)
    }
    fn ReadFocusForStyle(&self) -> StyleFocus {
        self.FocusForStyle()
    }
    fn ReadCachedDirectionality(&self, i: usize) -> foundation::TextDirection {
        self.CachedDirectionality(i)
    }
    fn ReadDirectionalityPresentationalHint(&self, i: usize) -> Option<foundation::TextDirection> {
        self.DirectionalityPresentationalHint(i)
    }
    fn ReadCustomElementState(&self, i: usize) -> crate::custom_elements::CustomElementState {
        self.CustomElementState(i)
    }
    fn ReadElementInternalsHasState(&self, i: usize, name: &str) -> bool {
        self.ElementInternalsHasState(i, name)
    }
    fn ReadPartNamesMap(&self, i: usize) -> Option<&DOMPartNamesMap> {
        self.PartNamesMap(i)
    }
    fn ReadPseudoElementFacts(&self, i: usize) -> Option<DOMPseudoElementFacts> {
        self.PseudoElementFacts(i)
    }
    fn ReadShadowPseudoId(&self, i: usize) -> Option<&str> {
        self.ShadowPseudoId(i)
    }
    fn ReadShadowRootMode(&self, i: usize) -> Option<DOMShadowRootMode> {
        self.ShadowRootMode(i)
    }
    fn ReadAnimationStyles(&self, id: u64) -> &StyleSamples {
        self.AnimationStyles(id)
    }
    fn ReadTransitionStyles(&self, id: u64) -> &StyleSamples {
        self.TransitionStyles(id)
    }
    fn ReadAnimationPropertyFlags(&self, id: u64) -> (bool, bool) {
        self.AnimationPropertyFlags(id)
    }
    fn ReadStyleTreeScope(
        &self,
        i: usize,
    ) -> Option<std::rc::Rc<foundation::Persistent<style_values::TreeScope>>> {
        self.StyleTreeScope(i)
    }
    fn ReadCharacterDataUTF16Slice(&self, i: usize) -> &[u16] {
        self.CharacterDataUTF16Slice(i)
    }
    fn ReadBackgroundAttributeImage(
        &self,
        i: usize,
    ) -> Result<Option<ValueRef>, PropertyParseError> {
        self.BackgroundAttributeImage(i)
    }
    fn ReadImageFallbackPart(&self, i: usize) -> Option<ImageFallbackPart> {
        self.ImageFallbackPart(i)
    }
    fn ReadImageAltTextForStyle(&self, i: usize) -> foundation::String {
        self.ImageAltTextForStyle(i)
    }
    fn ReadDateTimeStyleData(&self, i: usize) -> Option<&DateTimeStyleData> {
        self.DateTimeStyleData(i)
    }
    fn ReadSelectIsMultiple(&self, i: usize) -> bool {
        self.SelectIsMultiple(i)
    }
    fn ReadIsDataListForStyle(&self, i: usize) -> bool {
        self.IsDataListForStyle(i)
    }
    fn ReadTreeScopeContainsMultipleElementsWithId(&self, i: usize, id: &str) -> bool {
        self.TreeScopeContainsMultipleElementsWithId(i, id)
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

fn sparse_cursor<'a>(mut nodes: impl Iterator<Item = usize> + 'a) -> StyleNodeCursor<'a> {
    let first = nodes.next()?;
    Some(Box::new(std::iter::once(first).chain(nodes)))
}

impl IStyleNodeRegistry for Document {
    fn Focused(&self) -> StyleNodeCursor<'_> {
        sparse_cursor(self.FocusedUserActionElements())
    }
    fn Instances(&self) -> StyleNodeCursor<'_> {
        sparse_cursor(self.SVGInstanceElements())
    }
}
