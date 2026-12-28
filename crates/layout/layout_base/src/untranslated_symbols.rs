//! Link-time definitions for LayoutNG functions that the reduced LayoutNG
//! source snapshot declares (`extern` blocks in layout_base, layout_style,
//! layout_algo_inline, ...) but never defines, because their Chromium bodies
//! have not been translated.
//!
//! Only unreachable code references them: macOS ld64 and lld dead-strip those
//! callers before resolving symbols, while MSVC link.exe requires every
//! referenced external to exist. Each stub aborts with the symbol's name, so a
//! call that becomes reachable fails loudly instead of linking to garbage.
//! Translating a function from Chromium means deleting its name here.
//!
//! Only the MSVC linker requires these fallback definitions. Other linkers
//! can discard the unused references, and wasm-ld checks their signatures
//! even before dead stripping.
#![cfg(target_env = "msvc")]

#[cold]
#[inline(never)]
fn untranslated(name: &str) -> ! {
    eprintln!("untranslated LayoutNG symbol called: {name}");
    std::process::abort()
}

// The declarations' parameters are irrelevant: the stub never reads them and
// never returns.
macro_rules! untranslated {
    ($($name:ident),* $(,)?) => {
        $(
            #[unsafe(no_mangle)]
            pub extern "C" fn $name() -> ! {
                untranslated(stringify!($name))
            }
        )*
    };
}

untranslated!(
    AltCounterContentDataUpdateText,
    BasicShapeCircleFloatValueForRadiusInBox,
    BlockNodeFinishPageContainerLayoutFromPaged,
    BlockNodeGetCustomLayoutDefinitionFromCustom,
    BlockNodeHasIndexFromMathML,
    BlockNodeIsCustomLayoutLoadedFromCustom,
    BlockNodeScriptTypeFromMathML,
    ComputedStyleBaseHighlightOriginatingElementDataEqual,
    ComputedStyleBaseNonHighlightOriginatingElementDataEqual,
    ComputedStyleBuilderAddPaintImage,
    ComputedStyleBuilderGetVariableData,
    ComputedStyleBuilderMutableInheritedVariables,
    ComputedStyleBuilderMutableNonInheritedVariables,
    ComputedStyleCanMatchSizeContainerQueries,
    ComputedStyleGetBaseImportantSet,
    ComputedStyleGetBorderEdgeInfo,
    ComputedStyleIsInterleavingRoot,
    ComputedStyleIsRenderedInTopLayer,
    ComputedStyleMarkerShouldBeInside,
    ComputedStyleShouldApplyAnyContainment,
    ComputedStyleVisitedDependentColor,
    ContentDataConcatenateAltText,
    ContentDataHasAltCounterContent,
    CounterContentDataConstruct,
    CounterContentDataResolveCounterStyle,
    CountersAttachmentContextCalculateInitialValueForReversed,
    CountersAttachmentContextDeepClone,
    CountersAttachmentContextElementGeneratesListItemCounter,
    CountersAttachmentContextEnterObject,
    CountersAttachmentContextGetCounterValues,
    CountersAttachmentContextLeaveObject,
    CountersAttachmentContextNew,
    CSSVariableDataHash,
    DispatchLayoutObjectHasNonIsolatedBlendingDescendants,
    DispatchLayoutObjectInLayoutNGInlineFormattingContextWillChange,
    DispatchLayoutObjectIsMathMLRoot,
    DocumentMarkerGetType,
    FragmentRepeaterFinishRepeatableRoot,
    FragmentRepeaterLayoutRepeatableRoot,
    GridTrackListClear,
    GridTrackListToString,
    GridTrackRepeaterToString,
    InlineItemToString,
    InlineItemTypeToStringFromInline,
    LayoutBlockFlowPositionForPoint,
    LayoutBlockFlowShouldMoveCaretToHorizontalBoundaryWhenPastTopOrBottom,
    LayoutBlockImageChanged,
    LayoutBlockInvalidatePaint,
    LayoutBlockNodeAtPoint,
    LayoutBlockPaint,
    LayoutBlockPositionForPoint,
    LayoutBoxClearPaintFlagsProvider,
    LayoutBoxComputeCanCompositeBackgroundAttachmentFixedProvider,
    LayoutBoxGetCustomLayoutChildProvider,
    LayoutBoxHitTestAllPhasesProvider,
    LayoutBoxHitTestOverflowControlProvider,
    LayoutBoxImageChangedProvider,
    LayoutBoxInvalidatePaintProvider,
    LayoutBoxIsEligibleForPaintOrLayoutContainmentProvider,
    LayoutBoxIsEligibleForSizeContainmentProvider,
    LayoutBoxMayIntersectProvider,
    LayoutBoxNonOverflowingScrollRangesProvider,
    LayoutBoxPaintProvider,
    LayoutCounterDestructFromInline,
    LayoutCounterGenerateCounterTextFromInline,
    LayoutCounterTraceFromInline,
    LayoutCounterUpdateCounterFromInline,
    LayoutInlineDebugRect,
    LayoutInlineHitTestCulledInline,
    LayoutInlineLocalBoundingBoxRectForAccessibility,
    LayoutInputNodeGetCustomLayoutChildFromCustom,
    LayoutObjectAddDraggableRegionsProvider,
    LayoutObjectDebugRectProvider,
    LayoutObjectGetCachedPseudoElementStyleProvider,
    LayoutObjectHitTestAllPhasesProvider,
    LayoutObjectInvalidatePaintProvider,
    LayoutObjectIsMenuListProvider,
    LayoutObjectNodeAtPointProvider,
    LayoutObjectPaintProvider,
    LayoutObjectSetLayoutNeededForbiddenScopeConstructProvider,
    LayoutObjectSetLayoutNeededForbiddenScopeDestructProvider,
    LayoutObjectSetShouldInheritContainerTimingRootProvider,
    LayoutObjectTreeNew,
    LayoutObjectUpdateHitTestResultProvider,
    LayoutObjectVisibleToHitTestRequestProvider,
    LayoutTextDebugRect,
    LayoutTextFirstAbstractInlineTextBox,
    LayoutTextFragmentOwnerNodeId,
    LayoutTextFragmentUpdateHitTestResult,
    LayoutTextInsertedIntoTree,
    LayoutTextInvalidatePaint,
    LayoutTextLocalBoundingBoxRectForAccessibility,
    LayoutTextLocalQuadsInFlippedBlocksDirection,
    LayoutTextSetTextWithOffset,
    LayoutTextVisualOverflowRect,
    LayoutViewClearHitTestCacheProvider,
    LayoutViewCreateAnonymousPageLayoutObjectProvider,
    LayoutViewHitTestNoLifecycleUpdateProvider,
    LayoutViewHitTestProvider,
    LayoutViewInvalidateLayoutForCounterStyleChangesProvider,
    LayoutViewInvalidatePaintForViewAndDescendantsProvider,
    LayoutViewMapAncestorToLocalProvider,
    LayoutViewNamedPageAtIndexProvider,
    LayoutViewUpdateHitTestResultProvider,
    ListStyleTypeDataCreateSymbolsFunction,
    MutableForPaintingSetShouldDoFullPaintInvalidationProvider,
    MutableForPaintingSetShouldDoFullPaintInvalidationWithoutLayoutChangeProvider,
    NGInlineFormattingContextOf,
    OffsetMappingAcceptsPosition,
    OffsetMappingEndOfLastNonCollapsedContent,
    OffsetMappingForceGetFor,
    OffsetMappingGetCharacterBefore,
    OffsetMappingGetForPosition,
    OffsetMappingGetInlineFormattingContextOfPosition,
    OffsetMappingGetMappingUnitForPosition,
    OffsetMappingGetMappingUnitsForDOMRange,
    OffsetMappingGetTextContentOffset,
    OffsetMappingIsAfterNonCollapsedContent,
    OffsetMappingIsBeforeNonCollapsedContent,
    OffsetMappingStartOfNextNonCollapsedContent,
    PhysicalOffsetToString,
    StyleColorColorFromKeyword,
    StyleColorFormat,
    StyleColorIsColorKeyword,
    StyleColorToCSSValue,
    StyleInheritedVariablesSetData,
    StyleInitialDataEquals,
    StyleNonInheritedVariablesSetData,
    StyleSVGResourceAddClient,
    StyleSVGResourceConstruct,
    StyleSVGResourceDestroy,
    StyleSVGResourceRemoveClient,
    StyleVariablesFormat,
    StyleVariablesSetData,
    StyleVariablesSetValue,
    TextFitToString,
    UnresolvedAlphaColorConstruct,
    UnresolvedAlphaColorResolve,
    UnresolvedAlphaColorToCSSValue,
    UnresolvedColorFunctionFormat,
    UnresolvedColorMixToCSSValue,
    UnresolvedContrastColorConstruct,
    UnresolvedContrastColorResolve,
    UnresolvedContrastColorToCSSValue,
    UnresolvedRelativeColorConstruct,
    UnresolvedRelativeColorResolve,
    UnresolvedRelativeColorToCSSValue,
);
