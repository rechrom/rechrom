#![allow(non_snake_case, non_upper_case_globals)]
#![feature(allocator_api)]

pub use discardable_memory::DiscardableMemoryAllocator;
pub use memory_allocator::{CapturedHeap, HeapUsage, MemoryAllocator, MemoryStats};
pub use style::mutation::InitializeUserAgentStyleSheets;

use font_engine::description::FontFaceCatalog;
use layout::values::{FrameEnvironment, OverscrollType, Size, ViewportGeometry};
use layout::values::{ControlThemeMetrics, IntSize, ScrollbarThemeMetrics};
use layout::LayoutRegistry;
pub use animation as document_animation;
pub use animation::{AnimationEngine, IAnimationEngine};
pub use animation::embedder::{
    AnimationTimelineEngine, IAnimationTimelineEngine, CSSAnimationEngine, ICSSAnimationEngine,
    CSSTransitionEngine, ICSSTransitionEngine, WebAnimationEngine, IWebAnimationEngine,
    CompositorAnimationPlanningEngine, ICompositorAnimationPlanningEngine,
};
pub use document::{
    CSSAnimationEventEngine, DOMParserEngine, DocumentAnimationEngine, DocumentComponents,
    DocumentEngine, DocumentInput, DocumentUpdate, DocumentMutationEngine, DocumentScrollEngine, HTMLDocumentParserEngine,
    HTMLFragmentParserEngine, ICSSAnimationEventEngine, IDOMParserEngine, IDocumentAnimationEngine,
    IDocumentEngine, IDocumentMutationEngine, IDocumentScrollEngine, IHTMLDocumentParserEngine,
    IHTMLFragmentParserEngine, IMarkupParserEngine, IScrollEventEngine, IXMLParserEngine,
    MarkupParserEngine, ScriptableDocumentParser, ScrollEventEngine, XMLParserEngine,
};
pub use loader::fetch::{default_resource_fetch_engine, IResourceFetchEngine, ResourceFetchContext};
pub use loader::{
    default_document_loader_engine, default_loader_engine, document_loader_with_parser,
    loader_engine_with_document, page_decode_engine, page_resource_fetch_engine,
    DocumentParserDriver, FrameLoader as FrameLoaderEngine, FrameLoaderQueries, IDocumentLoaderEngine,
    DocumentParserEngine, IDocumentParserEngine, IFrameLoaderEngine, ILoaderEngine,
};
pub use interaction::{embedder::{DocumentEventEngine, IInteractionEngine, PageInteractionQueries}, InteractionEngine};
pub use interaction::embedder::validation;
pub use interaction::embedder::components::{
    InteractionComponents, IEventDispatchEngine, EventDispatchEngine, EventDispatch, EventDispatchMode, DispatchContext,
    AutoscrollBinding, CursorUpdateRequest, IEventHandlingEngine, EventHandlingEngine, WheelEventHandlingEngine, IHitTestingEngine, HitTestingEngine,
    GestureDetectionEngine, IGestureDetectionEngine, GestureTouchInput,
    GestureInputEngine, IGestureInputEngine, GestureInput,
    autoscroll, AutoscrollEngine, IAutoscrollEngine,
    DragAndDropToolType, DragHandlingResult, DragSourceEngine, DragSourceEnd, DragSourceFrame,
    DragSourceInput, IDragSourceEngine,
    DragTargetEngine, DragTargetTurn, DragTargetInput, DragTargetPhase, IDragTargetEngine, IDragTargetFrame,
    HoverEngine, HoverInput, HoverRegistration, HoverRegistry, IHoverEngine, IHoverTimerFrame,
    IHoverView,
    FocusedPluginKeyboardState, IKeyboardInputClient, IKeyboardInputEngine, InputFrame,
    KeyboardInputEngine, WidgetKeyboardState,
    ElementRemoval, INodeRemovalListener, NodeRemoval, NodeRemovalRegistration, NodeRemovalRegistry,
    IMouseInputEngine, MouseInput, MouseInputEngine,
    PointerInput, IPointerInputEngine, PointerInputEngine, PointerPacket,
    IWheelInputEngine, WheelInput, WheelInputEngine,
    FrameScrollControls, IFrameScrollbars, IScrollControlsClient, IScrollControlsEngine,
    ScrollControlsEngine,
    Cursor, CursorEngine, CursorInput, CursorRefresh, CursorSelection, CursorType,
    CursorUpdateRegistration, CursorUpdateRegistry, ICursorEngine,
    IHitTestTraversalEngine, HitTestTraversalEngine, HitTestTraversal, HitTestEngines,
    IFragmentHitTestEngine, FragmentHitTestEngine, FragmentHitTest, FragmentEntry,
    ITouchAdjustmentEngine, TouchAdjustmentEngine, TouchAdjustmentQuery,
    FrameScrollInput, IFrameScrollInput, IScrollingEngine, ScrollFrame, ScrollingEngine,
    IFocusEngine, FocusEngine, IInputFocus, FocusContext, FocusParams,
    ISelectionFocus, SelectionFocusContext, IPointerSelection, PointerSelectionBinding, PointerSelectionContext,
    ControlSelectionContext, ControlSelectionSource,
    DOMSelectionEngine, DOMSelectionQuery, IDOMSelectionEngine, ITextControlSelectionEngine,
    TextControlSelectionContext, TextControlSelectionEngine,
    FrameSelectionValue, ISelectionFocusEngine, SelectionFocusEffects, SelectionFocusEngine,
    SelectionFocusFrame, SelectionFocusKind, SelectionFocusTarget,
    ISelectionHandleEngine, SelectionEdit, SelectionHandleEngine, SelectionHandleUpdate,
    ILineNavigationEngine, LineNavigationEngine, PositionWithAffinity,
    IWordNavigationEngine, WordNavigation, WordNavigationEngine,
    ISentenceNavigationEngine, SentenceNavigation, SentenceNavigationEngine,
    IEditingBoundaryQuery, ILineNavigationQuery, ISelectionMovementQuery, ISentenceNavigationQuery, ITextNavigationQuery, IWordNavigationQuery,
    ISelectionModifierEngine, SelectionModifierEngine,
    SelectionMove, SelectionMovement, SelectionModifyAlteration, SelectionModifyDirection,
    SelectionModifyVerticalDirection, TextGranularity,
    ISelectionMutationEngine, SelectionEndpoints, SelectionMutation, SelectionMutationEngine,
    FrameMouseSelection, IPointerSelectionEngine, MouseEventWithSelectionHit, PointerHitResult,
    PointerSelectionEngine, SelectionContextMenuEvent, SelectionControllerState, WebInputEventResult,
    FrameFlatSelection, IPointerSelectionCommitEngine, PointerSelectionCommit,
    PointerSelectionCommitEngine, SetSelectionOptions,
    EventTargetRef, FrameSelectionPosition, IPointerSelectionRangeEngine,
    PointerSelectionExpansion, PointerSelectionExtension, PointerSelectionRangeEngine,
    ISelectionGeometryEngine, PageFrameSelection, SelectionContainment, SelectionContainmentResult,
    CaretBoundsQuery, NonLocatedCaret, NonLocatedSelection, NonLocatedSelectionFlags,
    SelectionGeometryEngine, SelectionPositionContext,
    ISelectionEngine, SelectionEngine, SelectionGeometry, SelectionHit, LayoutSelectionVisitor,
    IEditingEngine, EditingEngine, KeyboardEditContext, SelectionChange, SelectionChangeContext,
    CharacterInputContext, CharacterInputEngine, ICharacterInputEngine,
    EditorKeyboardContext, EditorKeyboardEngine, IEditorKeyboardEngine,
    IKeyBindingEngine, KeyBindingEngine,
    ITextEntryEngine, TextEntryContext, TextEntryEngine,
    ITextNewlineEngine, TextNewlineContext, TextNewlineEngine,
    ITextPasteEngine, TextPasteContext, TextPasteData, TextPasteEngine,
    CompositionMarkerContext, CompositionMarkerEffect, CompositionMarkerEngine,
    CompositionMarkerUpdate, ICompositionMarkerEngine,
    ITextInputInfoEngine, TextInputInfoContext, TextInputInfoEngine,
    CaretAppearance, CaretContext, CaretEngine, DragCaretEngine, FrameCaretChange,
    FrameCaretEngine, FrameCaretInput, ICaretEngine, ICaretFrame, IDragCaretEngine,
    IFrameCaretEngine, ISelectionPaintEngine, SelectionPaintChange, SelectionPaintEngine,
    IInputMethodEngine, ImeInputResult, InputMethodContext, InputMethodEngine, InputMethodEvent,
    DeleteDirection, ITextInsertionEngine, ITypingDeletionEngine, ITypingEngine, ImeTypingSelection,
    InsertedText, TextInsertionContext, TextInsertionEngine, TextInsertionResult, TypingBreak,
    TypingContext, TypingDeletionContext, TypingDeletionEngine, TypingDeletionResult, TypingEngine,
    TypingText,
    IParagraphBreakEngine, ParagraphBreak, ParagraphBreakEngine, ParagraphBreakPosition,
    ParagraphBreakResult, ParagraphExit,
    IWhitespaceRebalanceEngine, WhitespaceEdit, WhitespaceRebalanceEngine, WhitespaceRebalanceMode,
    WhitespaceRebalanceResult,
    IMarkupExportEngine, MarkupExportEngine, MarkupNodeContext, MarkupRangeContext,
    MarkupRangeResult, MarkupRangeSource,
    IMarkupImportEngine, MarkupImportContext, MarkupImportEngine, MarkupImportResult, MarkupSource,
    IParagraphMoveEngine, MovedParagraph, ParagraphCloneContext, ParagraphMoveContext,
    ParagraphMoveEngine, ParagraphMoveResult, ParagraphTransferContext,
    ApplyStyleContext, ApplyStyleEngine, CaretStyleContext, CaretStyleResult, IApplyStyleEngine,
    StyleApplication, StyleApplicationResult,
    ISelectionDeletionEngine, SelectionDeletionContext, SelectionDeletionEngine,
    SelectionDeletionOptions, SelectionDeletionResult,
    FragmentInsertionContext, FragmentInsertionEngine, FragmentPreparationContext,
    INbspNormalizationEngine, ISmartReplaceEngine, NbspNormalizationEngine, SmartReplaceEngine,
    ReplacementRange, StructuralCommand,
    FragmentPreparationEngine, IFragmentInsertionEngine, IFragmentPreparationEngine,
    ISelectionReplacementEngine, ReplacementFragment, ReplacementText, SelectionReplacementEngine,
    ReplacementResult, ReplacementAborted,
    ControlInsertionContext, ControlInsertionEngine, ControlKind, IControlInsertionEngine,
    IDragEditEngine, DragEditContext, DragEditEngine, DragFragment, DropContent, DropInsertion,
    ITextInputEngine, TextInputContext, TextInputEngine, TextInputError,
    IFormatCommandEngine, FormatCommandContext, FormatCommandEngine,
    IMoveCommandEngine, MoveCommandContext, MoveCommandEngine,
    ISelectionCommandEngine,
    DeleteCommandContext, DeleteCommandEngine, IDeleteCommandEngine,
    IHistoryCommandEngine, HistoryCommandContext, HistoryCommandEngine,
    BlockElementFormatter, BlockFormattingContext, BlockFormattingEngine, BlockFormattingResult,
    IBlockFormattingEngine,
    HistoryDirection, HistoryReplayContext, HistoryReplayEngine, IHistoryReplayEngine,
    ITypingCommandEngine, TypingCommandContext, TypingCommandEngine, SelectionCommandContext, SelectionCommandEngine,
    IFragmentCommandEngine, FragmentCommandContext, FragmentCommandEngine,
    IListCommandEngine, ListCommandContext, ListCommandEngine,
    IStyleCommandEngine, StyleCommandContext, StyleCommandEngine,
    ClipboardCommand, ClipboardCommandContext, ClipboardCommandEngine, IClipboardCommandEngine,
    EditingCommandType, EditingTriState, EditorCommandContext, EditorCommandEngine,
    EditorCommandError, EditorCommandSource, IEditorCommandEngine,
    IDefaultActionEngine, DefaultActionEngine, FrameDefaultActions, PopupInput, ValidationInput, IValidationMessageEngine, ValidationMessageEngine,
    ICloseWatcherEngine, ICloseWatcherEvents, CloseWatcherEngine, CloseWatcherInput,
    DialogEngine, IDialogEngine, IDialogHost, DialogInput, DialogEvent,
    DetailsOpenChange, DetailsToggleEngine, IDetailsToggleEngine,
    IPopoverInvokerEngine, PopoverInvokerEngine, PopoverTarget,
    PopoverEngine, IPopoverEngine, IPopoverHost, PopoverInput, PopoverEvent,
    InterestEngine, IInterestEngine, IInterestHost, InterestInput, InterestAction, InterestChange,
    MenuTriangleEngine, IMenuTriangleEngine, IMenuTriangleHost, MenuTriangleInput, MenuTriangleEvent,
    IPopupEngine, IPopupFrame, IPopupServices, PopupContext, PopupEngine, PopoverTriggerAction,
    ControlKeyEvent, ISelectControlEngine, ISelectControlFrame, SelectControlEngine,
    SelectControlEvent, SelectControlInput, SelectControlState,
    IMenuListSelectionEngine, IMenuListSelectionOwner, MenuListActiveOptionState,
    MenuListSelectionEngine, MenuListSelectionInput,
    IOptionSelectionEngine, IOptionSelectionOwner, OptionEvent, OptionScroll,
    OptionSelectionEngine, OptionSelectionInput,
    IListBoxAutoscroll, IListBoxSelectionEngine, IListBoxSelectionOwner, ListBoxKey, ListBoxSelectionEngine,
    ListBoxSelectionInput, ListBoxSelectionState, SelectMouseEvent, SkipDirection,
    ISelectPickerHost, ISelectPopupEngine, ISelectPopupHost, ISelectPopupOwner, SelectPopupEngine,
    SelectPopupEvent, SelectPopupInput,
    ActivationEngine, ActivationInput, ActivationInputType, ActivationTarget,
    ClickHandlingState, IActivationEngine, IActivationFrame,
    CheckableActivationEngine, CheckableInput, CheckableKind, ICheckableActivationEngine, ICheckableFrame,
    ActivationKey, IKeyboardActivationEngine, IKeyboardActivationFrame, IRadioNavigationEngine,
    IRadioNavigationFrame, KeyboardActivationEngine, KeyboardActivationEvent, KeyboardActivationInput,
    KeyboardActivationResult, KeyboardActivationTarget, RadioArrow, RadioNavigationEngine, RadioNavigationInput,
    ILabelActivationEngine, ILabelActivationFrame, LabelActivationEngine, LabelActivationInput,
    LabelActivationState,
    ISummaryActivationEngine, ISummaryActivationFrame, SummaryAction, SummaryActivationEngine,
    SummaryActivationEvent, SummaryActivationInput, SummaryTarget,
    FormData, FormDataEngine, FormDataError, FormDataInput, IFormDataEngine, IFormDataFrame,
    FormHistoryEngine, FormStateTaskRunner, IFormHistoryController, IFormHistoryEngine, IFormHistoryFrame,
    AnchorEngine, AnchorInput, IAnchorActions, IAnchorEngine,
    picker, ColorPickerEngine, FilePickerEngine, IColorPickerEngine, IColorPickerInput, IFilePickerEngine,
    IFilePickerInput, IFileSelection, IPickerActivation, IPickerEngine, PickerEngine, PickerReply, PickerTarget,
    IRangeInputEngine, RangeInput, RangeInputEngine, RangeKeyResult,
    IKeyboardDefaultEngine, IKeyboardDefaultFrame, KeyboardDefaultEngine, KeyboardDefaultInput,
    KeyboardScroll,
    ISpinButtonEngine, ISpinButtonFrame, ISpinButtonOwner, SpinButtonEngine, SpinButtonEvent,
    SpinButtonInput, SpinButtonMouse, SpinButtonState, SpinButtonTimer,
    ITemporalInputEngine, ITemporalInputFrame, ITemporalInputSession, TemporalFocus, TemporalInput,
    TemporalInputEngine, TemporalInputLocaleData, TemporalKey, TemporalNumberParser, TemporalTextSettings,
    FormResetEngine, FormResetInput, FormResetState, IFormResetEngine, IFormResetFrame,
    FormSubmissionEngine, FormSubmissionInput, FormSubmissionParameters, FormSubmissionState, FormSubmissionTrigger,
    IFormSubmissionEngine, IFormSubmissionFrame, ImplicitControl, RequestSubmitError, ScheduledSubmission,
    ControlValidation, ControlValidationInput, FormValidationEngine, FormValidationInput, IFormValidationEngine, IFormValidationFrame,
    ValidationRequired, ValidationTarget,
};
pub use platform::{font::FontServices, ContextOptions};
pub use loader::fetch::decode::{DecodeServices, IDecodeEngine, IWebFontEngine, WebFontEngine};
pub use font_engine::embedder::{
    FontComponents, FontMatchingEngine, FontMetricsEngine, FontRun, FontShapingEngine,
    IFontMatchingEngine, IFontMetricsEngine, IFontRasterEngine, IFontShapingEngine,
    ITextMeasurementEngine, StyleFontResult,
    ITypeface, ITypefaceEngine, TypefaceEngine, TypefaceMetricsEngine,
    ClipTextRequest, FontOutlineEngine, IFontOutlineEngine, OutlineCommand, OutlineVerb, OutlinedGlyph,
    TextMeasurementEngine, Utf16Glyph, Utf16Run,
};

pub use style::{queries::IStyleEngine, DocumentStyleError, StyleEngine};
pub use style::embedder::{
    ContainerConditionValue,
    IInterpolationApplicationEngine, InterpolationApplicationEngine, InterpolationContext, InterpolationKind,
    IVariableSubstitutionEngine, VariableSource, VariableSubstitution, VariableSubstitutionContext,
    VariableSubstitutionEngine,
    EasySelectorContext, EasySelectorEngine, IEasySelectorEngine,
    ISelectorCheckingEngine, SelectorCheckContext, SelectorCheckingEngine,
    ContainerEvaluationContext, ContainerEvaluationEngine, ContainerQueryEngine, ContainerQueryResult,
    ContainerCandidate, ContainerSearch, ContainerSelectionContext, ContainerSelectionEngine, IContainerEvaluationEngine,
    IContainerQueryEngine, IContainerSelectionEngine,
    ActiveStyleSheetCandidate, ActiveStyleSheetsContext, ActiveStyleSheetsEngine,
    IActiveStyleSheetsEngine, IRuleSetSynchronizationEngine, IStyleSheetEngine,
    IUserAgentStyleSheetEngine, UserAgentStyleSheetEngine,
    IStyleSheetSourceEngine, StyleSheetSourceEngine, StyleElementSource,
    InlineSheetCache, SheetSourceMode, ParsedStyleSheet,
    PreparedStyleSheets, RuleSetSynchronizationContext, RuleSetSynchronizationEngine,
    RuleSetUpdateResult, SheetMediaQuerySet, StyleSheetEngine, StyleSheetError, StyleSheetRequest,
    IInvalidationTraversalEngine, InvalidationTraversalContext, InvalidationTraversalEngine,
    IRuleSetInvalidationEngine, RuleSetInvalidationContext, RuleSetInvalidationEngine,
    IStyleInvalidationEngine, StyleComponents, StyleInvalidationContext, StyleInvalidationEngine, SelectorDependencies,
    IStyleRecalcEngine, RecalcChildrenContext, RecalcTraversal, StyleRecalcContext, StyleRecalcEngine,
    IStyleResolverEngine, SampledStyle, InterpolationResult, SVGLengthRequest, SVGLengthResult,
    StyleResolution, StyleResolutionFailure, StyleResolutionResult,
    ComputedStyleHandle, IPageStyleResolver, PageMarginSlot, PageMarginsStyle, PageStyleRequest, StyleResolveRequest, StyleResolverEngine,
    StyleValueRequest, ViewportStyleRequest,
    CSSValueRef, CascadeEffects, CascadeFallback, CascadeTarget, IStyleCascadeEngine, InlineStyleContext,
    CascadeOrigin, CascadePriority, StyleCascadeContext, StyleCascadeEngine,
    IStyleAdjusterEngine, StyleAdjusterEngine, StyleAdjustmentContext, UncacheableStyleContext,
    ControlAppearanceContext, ControlAppearanceEngine, IControlAppearanceEngine,
    IStyleRuleMatchingEngine, RuleMatchPurpose, RuleMatchingContext, StyleRuleMatchingEngine,
};
pub use layout::{lifecycle::ILayoutEngine, LayoutEngine};
pub use paint::{queries::IPaintEngine, PaintEngine};
pub use layerize::host::{assembly as layerization, ILayerizeEngine, LayerizeEngine};
pub use compositor::{output::IImplCompositorEngine, CompositorEngine as ImplCompositorEngine};
/// Input, animation, scheduling, tree synchronization, tile and drawing components for ImplCompositorEngine.
pub mod compositing {
    pub use compositor::frame::assembly;
    pub use compositor::input::{
        hit_testing, CompositorHitTestContext, CompositorHitTestingEngine,
        ICompositorHitTestingEngine, LayerHitTest,
        CompositorInput, CompositorInputContext, CompositorInputEngine, CompositorInputInit,
        CompositorInputResult, CompositorScrollGesture, ICompositorInputEngine, ScrollInputType,
        ScrollPhase, ScrollPhaseSource, TouchAction,
    };
    pub use compositor::output::{CompositorError, CompositorInputEffect};
    pub use compositor::frame::{
        ActivationContext, BeginImplFrameDeadlineMode, BeginImplFrameState, CommitContext,
        animation, CompositorAnimationEngine, CompositorAnimationInit, ICompositorAnimationEngine,
        image_animation, IImageAnimationEngine, ImageAnimationEngine, ImageAnimationInit,
        browser_controls, BrowserControlsEngine, IBrowserControlsEngine,
        viewport, IViewportEngine, ViewportEngine,
        image_decode, IImageDecodeCache, IImageDecodeCacheEngine, ImageDecodeCacheEngine,
        ImageDecodeCacheInit,
        image_tracking, CheckerImageTrackerEngine, DecodedImageTrackerEngine,
        ICheckerImageTrackerEngine, IDecodedImageTrackerEngine, IImageControllerEngine,
        ImageControllerEngine, ImageControllerInit, ImageTracking,
        resource_pool, IResourcePool, IResourcePoolEngine, ResourcePoolEngine, ResourcePoolInit,
        raster_buffer, IRasterBufferProvider, IRasterBufferProviderEngine,
        ISharedImageEngine, ISharedImageInterface, RasterBufferProviderEngine,
        RasterBufferProviderInit, SharedImageEngine, SharedImageInit,
        page_scale, IPageScaleAnimationEngine, PageScaleAnimationEngine,
        scrollbar_animation, IScrollbarAnimationEngine, ScrollbarAnimationEngine,
        CompositorFrame, CompositorFrameMetadata,
        DrawContext, DrawEngine, DrawResult,
        drawing, DamageTrackingContext, DamageTrackingEngine, DrawPropertiesContext,
        DrawPropertiesEngine, IDamageTrackingEngine, IDrawPropertiesEngine,
        IOcclusionEngine, IRenderSurfaceEngine, InitialRenderSurfaces, OcclusionContext,
        OcclusionEngine, RenderSurfaceContext, RenderSurfaceEngine, TreeDrawEngines,
        FrameContext, FrameEngine, FrameSubmissionContext, SubmitInfo,
        IDrawEngine, IFrameEngine, IRenderPassEngine,
        ISchedulerEngine, ITreeSyncEngine, RenderPassContentResult, RenderPassContext,
        passes, IQuadEngine, IRenderPassPruningEngine, ISurfacePassEngine, QuadContext,
        QuadEngine, RenderPassPruningContext, RenderPassPruningEngine, SurfacePassContext,
        SurfacePassEngine, RenderPassEngine, SchedulerAction, SchedulerContext, SchedulerEngine, TreeSyncEngine,
        tiling, IPictureLayerTilingEngine, IPictureLayerTilingSetEngine, ITilingPriorityGeometryEngine,
        PictureLayerTilingEngine, PictureLayerTilingSetEngine, TilingPriorityGeometryEngine,
        IRasterScaleEngine, ITileSizeEngine, PictureLayerEngines, RasterScaleEngine, TileSizeEngine,
        ITileInvalidationEngine, ITileReuseEngine, TileInvalidationEngine, TileReuseEngine,
        ITileOcclusionEngine, ITileRequirementEngine, TileOcclusionEngine, TileRequirementEngine,
        ITilePredecodeEngine, ITileRankingEngine, TilePredecodeEngine, TileRankingEngine,
        EvictionTilePriorityQueue, ITileAssignmentEngine, ITileEngine, ITilePriorityEngine,
        ITileManager, TileEvent, TileEventResult, TileImages, TileManagerCommand, TileManagerContext,
        TileManagerId, TileManagerInit, TileResources, ITileStore, ITileStoreEngine, ResidentTiles,
        PictureLayerTilingId, TileId, TileIndex, TileKey, TileStore, TileStoreEngine,
        ITileTaskEngine, PriorityBin, RasterQueueType, RasterTilePriorityQueue, ScheduledDecodeTasks,
        ScheduledRasterTasks, TileAssignmentConfig, TileAssignmentContext, TileAssignmentEngine,
        TileAssignmentOutcome, TileAssignmentQueue, TileDecodeTasks, TileDrawContext, TileEngine,
        TileMemoryLimitPolicy, TileMemoryUsage, TilePrepareContext, TilePriority, TilePriorityContext,
        TilePriorityEngine, TileRasterTasks, TileResolution, TileSchedulingStats, TileSchedulingStopReason,
        TileTaskEngine, TileTaskMembership, TreePriority,
    };
}
pub use raster::{
    default_raster_components, IRasterEngine, RasterComponents, RasterEngine, RasterBuffer, RasterOutput,
    RasterQueries, RasterRequest,
};
pub mod raster_engines {
    pub use raster::{
        default_drag_replay, ContentDisplayItemList, CpuPaintCanvas, DisplayListEngine,
        DocumentPaintRecord, DragImageSource, DragRecord, DragReplayEngine, DragSnapshots,
        DragTarget, DragText, FontRenderSettings, IDisplayListEngine, IDragReplayEngine,
        IImageDragEngine, IImageScaler, ILinkDragEngine, IOpaqueRasterEngine, IRasterSourceEngine,
        IRecordDragEngine, ITilePlaybackEngine, IUiSurfaceEngine, ImageDragEngine,
        ImageScalerEngine, LinkDragEngine, OpaqueRasterEngine, OpaqueRasterRects,
        PaintReplayEngine, RasterCanvas, RasterPlayback, RasterPlaybackParams, RasterSourceEngine,
        RecordDragEngine, ReplayFonts, SourcePlayback, TileTarget, UiSurfaceEngine,
    };
}
pub use page::{MainCompositor as CompositorEngine, NewPageRasterEngine};
pub use viz::{embedder as viz_engines, IVizEngine, VizEngine};
pub use renderer::{IRendererEngine, RendererEngine};
use std::cell::RefCell;
use std::io;
#[cfg(any(test, feature = "synchronous_presenter"))]
use std::path::Path;

pub mod begin_frame_source;
pub mod browser_context;
pub use browser_context::{BrowserContext, MemoryReport};
pub use icu::intl::{self, IntlProvider};
pub use javascript::{HostTimeZone, JavaScriptRuntime, QuickJsProvider, RuntimeOptions, ScriptRuntimeProvider, Wasm};
pub use javascript::wasm_engine::{self, WasmEngine, WasmProvider, WasmiProvider};
pub mod web_features;
pub use web_features::{WebFeature, WebFeatures, WorkerThreadFactory, WorkerTransportFactory};
pub use webapi::{media, native, webcrypto, WebApiFeatures, WebApiFeature, WebApiRegistry};
pub use media::{DefaultMediaProvider, MediaProvider};
pub use image_decoders::{DefaultImageProvider, ImageProvider, ImageEncoder, image_decoder, image_encoder};
pub use webcrypto::{CryptoCompletion, CryptoError, CryptoOperation, CryptoProvider, DefaultCryptoProvider};
pub mod web_modules {
    pub use crate::web_features::DedicatedWorker;
    pub use webapi::modules::{WebApiModules, Canvas2D, CanvasEncoding, ImageBitmap, ImageData, OffscreenCanvas, DOMGeometry, FontLoading, HTMLMedia, IndexedDB, PerformanceTimeline, StreamPipes, SVGDOM, URLPattern, WebAnimations, WebAudio, WebGL, WebGPU, XPath};
}
pub use script_runner::dom_mutation;
mod form_submission;
mod image_bitmap_service;
#[cfg(test)]
mod incremental_style_tests;
mod markup_sanitization;
pub mod mouse_wheel_phase_handler;
mod display_engines;
mod presenter;
pub use presenter::{FrameSignal, PageCompositor};
pub use main_compositor::{default_raster, LayerTreeViewDelegate, RasterFactory};
pub use display_engines::{DisplayEngines, DisplayReadback, DisplayRenderer, SynchronousEngines};
pub mod page;
pub use page::{
    default_page_compositor, default_page_paint, parse_html, DocumentEngines, MainCompositor, ILayerTreeView,
    FrameTarget, WebFrameWidget,
    InteractionModule, Page, PageConfig, ICompositorEngine,
    CompositorFactories, PageAssembly, PageFactories, PagePaint, PagePreferences, PageRendering, ScriptConfig,
    PrintedSheet, SnapshotCompositor, SnapshotFrame, SnapshotFrameBuilder,
};
#[cfg(test)]
mod page_parser_invalidation_tests;
#[cfg(test)]
mod page_resource_tests;
#[cfg(test)]
mod page_tests;
pub mod paint_artifact_raster;
mod plugin_registry;
#[cfg(test)]
mod svg_image_tests;
#[cfg(test)]
mod table_layout_tests;
#[cfg(test)]
mod test_thread;


pub use document_engines::{
    assemble_style, layout_instances, style_instances, CreateLayoutRegistry, CreateStyle,
    LayoutInstances, StyleBindings, StyleInstances,
};

#[cfg(test)]
#[test]
fn installed_layout_packages_keep_their_performance_owner() {
    let registry = CreateLayoutRegistry();
    let algorithms = &registry.algorithms;
    let objects = &registry.objects;
    let entries = [
        (algorithms.block.as_deref().map(|e| e.PerformanceOwner()), "block_layout"),
        (algorithms.flex.as_deref().map(|e| e.PerformanceOwner()), "flex_layout"),
        (algorithms.grid.as_deref().map(|e| e.PerformanceOwner()), "grid_layout"),
        (algorithms.table.as_deref().map(|e| e.PerformanceOwner()), "table_layout"),
        (algorithms.table.as_deref().map(|e| e.Row().PerformanceOwner()), "table_row"),
        (algorithms.table.as_deref().map(|e| e.Section().PerformanceOwner()), "table_section"),
        (algorithms.replaced.as_deref().map(|e| e.PerformanceOwner()), "replaced_layout"),
        (algorithms.fieldset.as_deref().map(|e| e.PerformanceOwner()), "fieldset_layout"),
        (algorithms.multicol.as_deref().map(|e| e.PerformanceOwner()), "multicol_layout"),
        (objects.floats.as_deref().map(|e| e.PerformanceOwner()), "float_placement"),
        (objects.floats.as_deref().and_then(|e| e.ShapePerformanceOwner()), "shape_outside"),
        (objects.list.as_deref().map(|e| e.PerformanceOwner()), "list_markers"),
        (objects.forms.as_deref().map(|e| e.PerformanceOwner()), "form_controls"),
    ];
    if foundation::WEB_MODULES.svg.is_some() {
        assert_eq!(objects.svg.as_ref().unwrap().PerformanceOwner(), "layout_algo_svg");
    } else {
        assert!(objects.svg.is_none());
    }
    for (actual, expected) in entries {
        assert_eq!(actual, Some(expected));
    }
    #[cfg(feature = "inline_layout")]
    for (actual, expected) in [
        (objects.out_of_flow.as_deref().map(|e| e.PerformanceOwner()), "out_of_flow"),
        (algorithms.inline.as_deref().map(|e| e.PerformanceOwner()), "inline_layout"),
    ] {
        assert_eq!(actual, Some(expected));
    }
}

/// The document decoder is independent of the bitmap provider. Delay all
/// environment and layout construction until the embedding requests SVG.
#[inline(always)]
pub(crate) fn document_image_decoder(
    svg: Option<foundation::SvgRendering>,
    host: &PageHostEnvironment,
) -> Option<std::rc::Rc<RefCell<dyn image_resource::DocumentImageDecoder>>> {
    svg?;
    Some(document_image_decoder_with_engines(
        host, StyleComponents::default(), Box::new(AnimationEngine::WithoutScript()),
    ))
}

fn document_image_decoder_with_engines(
    host: &PageHostEnvironment,
    components: StyleComponents,
    animation: Box<dyn IAnimationEngine>,
) -> std::rc::Rc<RefCell<dyn image_resource::DocumentImageDecoder>> {
    let decoder = CreateSVGImageDecoderWithEngines(&CreateLayoutRegistry(), host, components, animation);
    std::rc::Rc::new(RefCell::new(decoder))
}

/// Assemble an isolated SVG document with the browser's retained UA rules.
pub fn CreateSVGImageDecoder(registry: &LayoutRegistry) -> document_image::SVGImageDecoder {
    // The image container replaces this placeholder viewport before Layout.
    // Reuse the existing immutable browser font/theme inputs rather than an
    // empty generic environment, which is not a complete browser host.
    CreateSVGImageDecoderWithEnvironment(registry, &CreatePageHostEnvironment(0, 0))
}

/// SVG image documents share the embedding's environment, platform faces and
/// UA rules, while retaining their own container, style, layout and paint
/// lifecycle (IsolatedSVGDocumentHost: the image's own Page and
/// LocalFrameView, svg_image.cc).
pub fn CreateSVGImageDecoderWithEnvironment(
    registry: &LayoutRegistry,
    host: &PageHostEnvironment,
) -> document_image::SVGImageDecoder {
    CreateSVGImageDecoderWithStyle(registry, host, StyleComponents::default())
}

/// Each resource gets a fresh document and caches. Only the selected
/// algorithms are shared across isolated SVG image documents.
pub fn CreateSVGImageDecoderWithStyle(
    registry: &LayoutRegistry,
    host: &PageHostEnvironment,
    components: StyleComponents,
) -> document_image::SVGImageDecoder {
    CreateSVGImageDecoderWithEngines(
        registry, host, components, Box::new(AnimationEngine::WithoutScript()),
    )
}

/// The selected animation engine supplies fresh clocks for animated resources.
pub fn CreateSVGImageDecoderWithEngines(
    registry: &LayoutRegistry,
    host: &PageHostEnvironment,
    components: StyleComponents,
    animation: Box<dyn IAnimationEngine>,
) -> document_image::SVGImageDecoder {
    // The isolated image Page shares the host's FontCache when it has one;
    // otherwise it builds one over the platform catalog.
    let environment = if host.environment.font_engine.is_some() {
        host.environment.clone()
    } else {
        let faces: Vec<_> = host.fonts.iter().cloned().collect();
        host.environment.clone().WithFontFaces(&faces)
    };
    // The isolated page's ResourceFetcher serves its data: URLs as static
    // data (ResourceFetcher::CreateResourceForStaticData), with the default
    // loader's response limit (DefaultURLLoaderOptions::max_response_bytes).
    fn StaticDataFetcher(url: &str) -> std::io::Result<(Vec<u8>, String)> {
        loader::network::DecodeStaticDataURL(url, 64 * 1024 * 1024)
    }
    document_image::SVGImageDecoder::with_engines(
        registry, &environment, StaticDataFetcher, host.web_api.images.clone(), components, animation,
    )
}

/// Browser-process platform-font backend service. Chromium's
/// FontPlatformData cache survives Document replacement on the renderer main
/// thread; the embedding retains this bounded service while each Document
/// keeps its own FontEngine, selection and layout state.
pub type BrowserFontBackendFactory = Option<std::sync::Arc<dyn font_engine::embedder::IFontRasterEngine>>;

/// Standalone frames use the built-in font backend. Native hosts pass
/// their backend through ContextOptions::fonts instead.
pub fn CreateBrowserFontBackendFactory() -> BrowserFontBackendFactory {
    None
}

/// WebThemeEngine::GetSize(kPartScrollbarUpArrow) for the renderer's web
/// NativeTheme instance (web_theme_engine_default.cc:191-196, also used by
/// WebThemeEngineMac). Recompute after the host changes the overlay
/// preference carried by `scrollbar_theme`.
///
/// - macOS: the web instance is NativeThemeAura (native_theme.cc:66-68).
///   kOverlayScrollbar is enabled there in "device" mode
///   (native_theme_features.cc:15-26,81-89) and the native-UI instance
///   copies the OS overlay preference onto it (native_theme.cc:89-104,
///   600-606), so the button width is 10 + 1 for overlay scrollbars
///   (native_theme_aura.cc:95-110, overlay_scrollbar_constants.h:13-14) and
///   NativeThemeBase's 15x14 otherwise (native_theme_base.cc:269-271).
/// - Windows and Linux: IsFluentScrollbarEnabled() is true
///   (native_theme_features.cc:68-75), so the web instance is
///   NativeThemeFluent (native_theme.cc:75-84), whose button is always
///   kScrollbarThickness x kScrollbarButtonSideLength = 15x18
///   (native_theme_fluent.cc:75-77, native_theme_fluent.h:35-39).
pub fn UpdateWebNativeThemeScrollbarPartSizes(environment: &mut FrameEnvironment) {
    let up_arrow = if environment.scrollbar_theme.as_ref()
        .is_some_and(|theme| theme.uses_macos_painted_scrollbars)
    {
        let overlay = environment
            .scrollbar_theme
            .as_ref()
            .is_some_and(|theme| theme.uses_overlay_scrollbars);
        if overlay {
            IntSize {
                width: 10 + 1,
                height: 14,
            }
        } else {
            IntSize {
                width: 15,
                height: 14,
            }
        }
    } else {
        IntSize { width: 15, height: 18 }
    };
    environment.control_theme.scrollbar_up_arrow = Some(up_arrow);
}

/// The embedder's inputs at Page creation (WebViewImpl::Create with its
/// WebPreferences, WebFrameWidgetImpl::Resize, and the FontCache's platform
/// faces): the page-level environment every frame's Layout shares
/// (`LayoutMutation::SetFrameEnvironment`), the local root widget's initial
/// size (`FrameUpdate::SetLayoutSize` through the main LocalFrameView) and
/// the platform face catalog each Document's FontCache starts from.
#[derive(Clone)]
pub struct PageHostEnvironment {
    /// This Page's allocator. Modules create named children when assembled.
    pub memory_allocator: MemoryAllocator,
    pub discardable_memory: Option<DiscardableMemoryAllocator>,
    /// Shared across this profile's Pages. None uses the standalone cache.
    pub code_cache: Option<std::sync::Arc<crate::page::GeneratedCodeCache>>,
    pub web_api: WebApiFeatures,
    pub word_break: std::sync::Arc<dyn intl::WordBreakProvider>,
    pub collation: Option<std::sync::Arc<dyn intl::CollationProvider>>,
    pub font_services: platform::font::FontServices,
    pub input: platform::InputPreferences,
    pub compositor: platform::CompositorPreferences,
    pub navigator_platform: String,
    pub execution_context: platform::ExecutionContextPreferences,
    pub media: platform::MediaServices,
    pub environment: FrameEnvironment,
    /// LocalFrameView::SetLayoutSize: the initial containing block size.
    pub layout_size: Size,
    /// The widget's viewport facts at that size (none for a bare fixture
    /// frame, whose viewport is its layout size).
    pub viewport: Option<ViewportGeometry>,
    /// FontCache's platform faces (the emergency last-resort face until the
    /// host resolves platform matches).
    pub fonts: FontFaceCatalog,
    /// The host's pointer-device WebPreferences (primary and available
    /// pointer and hover types, max touch points), which WebViewImpl copies
    /// into the Page's Settings.
    pub pointer_device: style::media_queries::web_preferences::PointerDeviceSettings,
}

impl PageHostEnvironment {
    /// Bind only the selected playback backend to this Page's platform.
    /// The independent Web Audio graph can still use its output device.
    pub fn set_media_provider(&mut self, provider: Option<std::sync::Arc<dyn MediaProvider>>) {
        self.web_api.media = provider.map_or_else(media::MediaPlayerFactory::default, |provider| {
            media::MediaPlayerFactory::bind(provider, self.media.video.clone())
        });
    }
}

/// Portable single-pointer defaults for standalone frame fixtures.
pub fn LoadPointerDeviceSettings() -> style::media_queries::web_preferences::PointerDeviceSettings {
    pointer_settings(Default::default())
}

/// SlowWebPreferenceCache::Update's pointer fields
/// (content/browser/web_contents/slow_web_preference_cache.cc:179-186): the
/// host's available pointer and hover types (ui::
/// GetAvailablePointerAndHoverTypes), the primary types chosen from them
/// (ui::GetPrimaryPointerType / GetPrimaryHoverType) and ui::MaxTouchPoints,
/// each asked of the platform's ui/base/pointer implementation.
fn pointer_settings(devices: platform::pointer_device::PointerDevices)
    -> style::media_queries::web_preferences::PointerDeviceSettings
{
    use style::media_queries::web_preferences::{HoverType, PointerDeviceSettings, PointerType};
    PointerDeviceSettings {
        primary_pointer_type: PointerType::FromUiPointerType(devices.primary_pointer),
        available_pointer_types: devices.pointer_types,
        primary_hover_type: HoverType::FromUiHoverType(devices.primary_hover),
        available_hover_types: devices.hover_types,
        max_touch_points: devices.max_touch_points,
    }
}

/// Create a standalone environment using bundled fonts and portable defaults.
/// Hosts supply their options via CreatePageHostEnvironmentWithOptions.
pub fn CreatePageHostEnvironment(width: u32, height: u32) -> PageHostEnvironment {
    CreatePageHostEnvironmentWithOptions(width, height, &platform::ContextOptions::default())
}

pub fn CreatePageHostEnvironmentWithFontBackendFactory(
    width: u32,
    height: u32,
    font_backend_factory: BrowserFontBackendFactory,
) -> PageHostEnvironment {
    let mut options = platform::ContextOptions::default();
    options.fonts.engines.raster = font_backend_factory;
    CreatePageHostEnvironmentWithOptions(width, height, &options)
}

pub fn CreatePageHostEnvironmentWithOptions(
    width: u32,
    height: u32,
    options: &platform::ContextOptions,
) -> PageHostEnvironment {
    // Standalone Page constructors preserve the standard Web Crypto and media backends.
    // BrowserContext supplies the embedding's selection independently.
    let mut host = page_environment(width, height, options, None, None);
    host.web_api.register(foundation::WEB_MODULES.api);
    host.web_api.crypto = Some(std::sync::Arc::new(DefaultCryptoProvider));
    host.web_api.images = Some(std::sync::Arc::new(DefaultImageProvider));
    host.set_media_provider(Some(std::sync::Arc::new(DefaultMediaProvider::default())));
    host
}

fn page_environment(
    width: u32,
    height: u32,
    options: &platform::ContextOptions,
    intl: Option<&IntlProvider>,
    discardable_memory: Option<DiscardableMemoryAllocator>,
) -> PageHostEnvironment {
    PageHostEnvironment {
        memory_allocator: Default::default(),
        discardable_memory,
        code_cache: None,
        web_api: WebApiFeatures::new(),
        word_break: intl.map_or_else(
            || std::sync::Arc::new(intl::UnicodeWordBreakProvider) as _,
            |p| p.word_break.clone(),
        ),
        collation: intl.map(|p| p.collation.clone()),
        font_services: options.fonts.resolve().clone(),
        input: options.input,
        compositor: options.compositor,
        navigator_platform: options.user_agent.navigator.clone(),
        execution_context: options.execution_context,
        media: options.media.clone(),
        environment: frame_environment_for_view(
            width, height, options.fonts.engines.clone(), (options.system_colors)(), options.theme,
        ),
        layout_size: Size {
            width: f64::from(width),
            height: f64::from(height),
        },
        viewport: Some(CreateViewportGeometry(width, height)),
        fonts: prepared_font_catalog(&options.fonts),
        pointer_device: pointer_settings((options.pointer_devices)()),
    }
}

/// A staging Document can use the same screen and style inputs without
/// constructing a Page, its interaction options or a script agent.
fn frame_environment_for_view(
    width: u32,
    height: u32,
    fonts: FontComponents,
    colors: Option<style_values::NativeSystemColors>,
    theme: platform::RendererTheme,
) -> FrameEnvironment {
    FrameEnvironment {
        // Standalone Pages have one virtual display until the embedder
        // supplies its own. Child frames never create another screen.
        screen_info: Some(platform::display::ScreenInfo::new(
            platform::display::ScreenRect::new(0, 0, width as i32, height as i32),
            1.0,
        )),
        ..frame_environment(fonts, colors, theme)
    }
}

/// The widget's viewport facts for a `width` x `height` DIP widget
/// (VisualViewport / LocalFrameView geometry with transform overscroll).
pub fn CreateViewportGeometry(width: u32, height: u32) -> ViewportGeometry {
    ViewportGeometry {
        // Blink: the widget supplies the main frame's viewport, which has
        // no LocalOwner (layout_view.cc:445-498). Embedded frames get their
        // own geometry from UpdateFrameViewSize.
        is_main_frame: true,
        size: IntSize {
            width: width.try_into().expect("viewport width exceeds i32"),
            height: height.try_into().expect("viewport height exceeds i32"),
        },
        overscroll_type: OverscrollType::kTransform,
        ..ViewportGeometry::default()
    }
}

/// The page-level environment (WebPreferences / Settings, the web
/// NativeTheme's metrics and the platform font backend) every frame's Layout
/// shares through `LayoutMutation::SetFrameEnvironment`.
pub fn CreateFrameEnvironment() -> FrameEnvironment {
    CreateFrameEnvironmentWithFontBackendFactory(CreateBrowserFontBackendFactory())
}

pub fn CreateFrameEnvironmentWithFontBackendFactory(
    font_backend_factory: BrowserFontBackendFactory,
) -> FrameEnvironment {
    frame_environment(
        FontComponents { raster: font_backend_factory, ..Default::default() },
        None, Default::default(),
    )
}

fn frame_environment(
    font_components: FontComponents,
    colors: Option<style_values::NativeSystemColors>,
    theme: platform::RendererTheme,
) -> FrameEnvironment {
    let started = browser_tracing::profile_input()
        .then(std::time::Instant::now);
    let mut environment = FrameEnvironment::new(font_components);
    // Blink's SimpleFontData and HarfBuzzFace take metrics and advances from
    // the same SkFont strike used by paint. Keep that host service behind the
    // existing IFontRasterEngine package boundary, but do not recreate its
    // platform-data cache for every Document navigation.
    environment.scrollbar_theme = Some(ScrollbarThemeMetrics {
        auto_thickness: 16,
        thin_thickness: 14,
        minimum_thumb_length: 26,
        has_buttons: false,
        uses_overlay_scrollbars: true,
        is_solid_color: false,
        uses_macos_painted_scrollbars: false,
        ..ScrollbarThemeMetrics::default()
    });
    environment.control_theme = ControlThemeMetrics {
        checkbox: Some(IntSize {
            width: 13,
            height: 13,
        }),
        radio: Some(IntSize {
            width: 13,
            height: 13,
        }),
        scrollbar_up_arrow: None,
    };
    UpdateWebNativeThemeScrollbarPartSizes(&mut environment);
    // The browser's ColorProvider (AddCssSystemColorMixer,
    // ui/color/css_system_color_mixer.cc:111-123) maps the platform's native
    // colors onto the CSS system colors the renderer's color maps carry.
    environment.native_system_colors = colors;
    environment.theme = theme;
    environment.font_queries = Some(font_engine::system::FontQueryCollector::default());
    if let Some(started) = started {
        eprintln!(
            "browser-environment-profile ms={:.3}",
            started.elapsed().as_secs_f64() * 1000.0
        );
    }
    environment
}

thread_local! {
    /// One catalog snapshot per thread, so every default host shares the
    /// FontCache's platform faces by identity.
    static PLATFORM_FONT_CATALOG: FontFaceCatalog = vec![font_engine::description::FontFace {
        family: "Rechrom Emergency".into(),
        bytes: font_engine::embedder::SharedFontBytes::from_static(include_bytes!(
            "../../../../assets/fonts/Roboto-Regular.ttf"
        )),
        fallback_role: font_engine::description::FontFallbackRole::kLastResort,
        ..Default::default()
    }]
    .into();
}

// Use the same provider as decoded @font-face data. Keep the static catalog
// free of context-specific handles, including in non-painting staging documents.
fn prepared_font_catalog(services: &platform::font::FontServices) -> FontFaceCatalog {
    let mut catalog = CreatePlatformFontCatalog();
    if let Some(create) = &services.create_from_data {
        for face in &mut catalog {
            if let Some(selected) = create(&face.bytes) {
                face.bytes = selected;
            }
        }
    }
    catalog
}

/// The FontCache's platform faces before any host lookup: a small immutable
/// emergency face that permits speculative layout while the host resolves
/// actual CSS/platform matches. No installed font catalog is opened or parsed
/// here; query completion happens before publication.
pub fn CreatePlatformFontCatalog() -> FontFaceCatalog {
    PLATFORM_FONT_CATALOG.with(Clone::clone)
}

#[cfg(any(test, feature = "synchronous_presenter"))]
/// Render inline HTML through the same persistent Page lifecycle as URL
/// navigation. A hierarchical in-memory document URL preserves the source
/// URL semantics required by same-document SVG/CSS fragment references.
pub fn RenderHtml(source: &str, width: u32, height: u32) -> Vec<u8> {
    RenderHtmlWithOptions(source, width, height, &platform::ContextOptions::default())
}

#[cfg(any(test, feature = "synchronous_presenter"))]
pub fn RenderHtmlWithOptions(
    source: &str,
    width: u32,
    height: u32,
    context_options: &platform::ContextOptions,
) -> Vec<u8> {
    let options = loader::network::DefaultURLLoaderOptions {
        backend: context_options.http.clone(),
        ..Default::default()
    };
    let mut loader = loader::network::DefaultURLLoader::new(options.clone())
        .expect("HTML render URL loader creation failed");
    let url = "memory://render-html/document.html";
    loader
        .RegisterMemoryURL(
            url.to_owned(),
            "text/html".to_owned(),
            source.as_bytes().to_vec(),
            "utf-8".to_owned(),
        )
        .expect("HTML render source registration failed");
    let mut page = page::OpenUrlWithDefaultLoader(
        url,
        CreatePageHostEnvironmentWithOptions(width, height, context_options),
        std::rc::Rc::new(RefCell::new(page::NullPageClient::default())),
        options,
        loader,
    )
    .expect("HTML render navigation failed");
    page.RunTask().expect("HTML render task failed");
    RenderPagePng(&mut page, width, height).expect("HTML render presentation failed")
}

#[cfg(any(test, feature = "synchronous_presenter"))]
fn RenderPagePng(page: &mut page::Page, width: u32, height: u32) -> io::Result<Vec<u8>> {
    let mut pixels = vec![0u32; width as usize * height as usize];
    page.PaintInto(
        width,
        height,
        1.0,
        &mut pixels,
        renderer::PixelFormat::Rgba8888,
        width as usize,
    )?;
    // Rgba8888 is packed as host N32 with red in the low byte; serialize the
    // completed Renderer target into the byte order consumed by PNG encoding.
    let rgba = pixels
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect::<Vec<_>>();
    Ok(raster::EncodeRgbaPng(&rgba, width, height))
}

#[cfg(any(test, feature = "synchronous_presenter"))]
pub fn RenderFile(path: &Path, width: u32, height: u32) -> io::Result<Vec<u8>> {
    let path = std::fs::canonicalize(path)?;
    let url = url::Url::from_file_path(&path).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("cannot convert path to file URL: {}", path.display()),
        )
    })?;
    RenderUrl(url.as_str(), width, height)
}

#[cfg(any(test, feature = "synchronous_presenter"))]
pub fn RenderUrl(url: &str, width: u32, height: u32) -> std::io::Result<Vec<u8>> {
    RenderUrlWithOptions(url, width, height, &platform::ContextOptions::default())
}

#[cfg(any(test, feature = "synchronous_presenter"))]
pub fn RenderUrlWithOptions(
    url: &str,
    width: u32,
    height: u32,
    context_options: &platform::ContextOptions,
) -> std::io::Result<Vec<u8>> {
    let mut page = page::OpenUrlWithOptions(
        url,
        width,
        height,
        std::rc::Rc::new(RefCell::new(page::NullPageClient::default())),
        context_options,
    )?;
    page.RunTask()?;
    RenderPagePng(&mut page, width, height)
}

#[cfg(any(test, feature = "synchronous_presenter"))]
pub fn RenderUrlTranslatedPng(url: &str, width: u32, height: u32) -> io::Result<Vec<u8>> {
    RenderUrl(url, width, height)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn svg_profile_exports_shape_fragments() {
        // The layout_base `pixel_testdata/algorithm_profiles/svg.html`
        // profile no longer exists; this inline document keeps its two SVG
        // shapes (a rect and an ellipse).
        const SVG_PROFILE: &str = "<!doctype html><html><body style='margin:0'>\
            <svg width='400' height='320'>\
            <rect x='10' y='10' width='120' height='80' fill='#123456'/>\
            <ellipse cx='240' cy='160' rx='80' ry='50' fill='#654321'/>\
            </svg></body></html>";
        let directory =
            std::env::temp_dir().join(format!("rechrom-svg-profile-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let fixture = directory.join("svg.html");
        std::fs::write(&fixture, SVG_PROFILE).unwrap();
        let url = url::Url::from_file_path(&fixture).unwrap();
        let mut page = page::OpenUrl(
            url.as_str(),
            400,
            320,
            std::rc::Rc::new(RefCell::new(page::NullPageClient::default())),
        )
        .unwrap();
        page.RunTask().unwrap();
        fn inspect(node: layout::result::PaintFragmentCursor<'_>, shapes: &mut usize) {
            if node.paint.SvgShape().is_some() {
                *shapes += 1;
            }
            for child in node.Children() {
                inspect(child, shapes);
            }
        }
        let mut shapes = 0;
        {
            let _document_lease = page.LeaseLayoutDocument();
            let presented = page.CurrentFrame().unwrap();
            let root =
                layout::result::PaintFragmentCursor::FromHandle(&presented.fragments);
            inspect(root, &mut shapes);
        }
        assert_eq!(shapes, 2);
        {
            use paint::artifact::DisplayItemType;
            let list = page.CurrentPaintArtifact().unwrap();
            assert!(list
                .items
                .iter()
                .any(|item| item.r#type == DisplayItemType::kDrawRect));
            assert!(list
                .items
                .iter()
                .any(|item| item.r#type == DisplayItemType::kDrawEllipse));
        }
        drop(page);
        let _ = std::fs::remove_dir_all(&directory);
    }

    fn generated_after_clears_nested_floats_like_cpp_reference() {
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/pseudo-clearfix.html");
        let url = url::Url::from_file_path(&fixture).unwrap();
        let actual = RenderUrlTranslatedPng(url.as_str(), 160, 100).unwrap();
        let reference = include_bytes!("../tests/fixtures/pseudo-clearfix.expected.png");
        assert_eq!(actual, reference);
    }

    // Live acceptance probe for the resource path. This site currently
    // redirects HTTP to HTTPS, links a relative stylesheet, and that
    // stylesheet refers to a relative image. Keep it ignored in offline CI.
    #[test]
    #[ignore = "requires access to the public webtemplate site"]
    fn live_webtemplate_redirect_relative_css_and_css_resource() {
        let loader = std::rc::Rc::new(RefCell::new(
            loader::network::DefaultURLLoader::new(loader::network::DefaultURLLoaderOptions {
                backend: crate::test_thread::network_platform().http,
                ..Default::default()
            })
                .unwrap(),
        ));
        let resources = loader::fetch::resource_fetch_engine_with_transport(loader, String::new());
        let document_response = loader::fetch::RequireResponse(loader::fetch::AwaitResource(
            &mut resources.Start(loader::network::URLRequest {
                url: "http://www.cjpj.de/webtemplate.htm".into(),
                destination: loader::network::RequestDestination::kDocument,
                ..Default::default()
            }),
        ))
        .unwrap();
        assert_eq!(document_response.status_code, 200);
        assert_eq!(
            document_response.final_url,
            "https://www.cjpj.de/webtemplate.htm"
        );
        let source = loader::document_loader::DecodeText(&document_response).unwrap();
        let css_href = "./css/simpleweb.css?080526";
        assert!(source.contains(&format!("href=\"{css_href}\"")));
        let document = html_parser::html_parser::ParseHTML(&source);
        assert!((0..document.GetDocument().NodeCount())
            .any(|index| document.GetDocument().Node(index).IsHTMLElement("main")));
        let css_url = loader::document_loader::ResolveUrl(&document_response.final_url, css_href).unwrap();
        assert_eq!(css_url, "https://www.cjpj.de/css/simpleweb.css?080526");
        resources.Context().SetDocumentURL(document_response.final_url.clone());
        let css_response = loader::fetch::RequireResponse(loader::fetch::AwaitResource(
            &mut resources.Start(loader::network::URLRequest {
                url: css_url,
                referrer: document_response.final_url.clone(),
                destination: loader::network::RequestDestination::kStyleSheet,
                ..Default::default()
            }),
        ))
        .unwrap();
        assert_eq!(css_response.status_code, 200);
        assert_eq!(css_response.mime_type, "text/css");
        let css = loader::document_loader::DecodeText(&css_response).unwrap();
        assert!(css.contains("url(../images/extlink2.png)"));
        let image_url =
            loader::document_loader::ResolveUrl(&css_response.final_url, "../../images/extlink2.png").unwrap();
        assert_eq!(image_url, "https://www.cjpj.de/images/extlink2.png");
        let image_response = loader::fetch::RequireResponse(loader::fetch::AwaitResource(
            &mut resources.Start(loader::network::URLRequest {
                url: image_url,
                referrer: css_response.final_url.clone(),
                destination: loader::network::RequestDestination::kImage,
                ..Default::default()
            }),
        ))
        .unwrap();
        assert_eq!(image_response.status_code, 200);
        assert_eq!(image_response.mime_type, "image/png");
        assert!(!image_response.body.is_empty());
    }

    const REFERENCE: &[u8] = include_bytes!("../tests/fixtures/block-only-reference.png");
    const HTML: &str = include_str!("../tests/fixtures/block-only.html");
    const VARIANT: &str = include_str!("../tests/fixtures/block-variant.html");
    const VARIANT_REFERENCE: &[u8] =
        include_bytes!("../tests/fixtures/block-variant-reference.png");
    const DEFAULT_MARGIN: &str = include_str!("../tests/fixtures/block-default-margin.html");
    const DEFAULT_MARGIN_REFERENCE: &[u8] =
        include_bytes!("../tests/fixtures/block-default-margin-reference.png");
    const SELECTOR: &str = include_str!("../tests/fixtures/block-selector.html");
    const SELECTOR_REFERENCE: &[u8] =
        include_bytes!("../tests/fixtures/block-selector-reference.png");
    const INLINE_STYLE: &str = include_str!("../tests/fixtures/block-inline-style.html");
    const INLINE_STYLE_REFERENCE: &[u8] =
        include_bytes!("../tests/fixtures/block-inline-style-reference.png");
    const SIDE_BORDERS: &str = include_str!("../tests/fixtures/block-side-borders.html");
    const SIDE_BORDERS_REFERENCE: &[u8] =
        include_bytes!("../tests/fixtures/block-side-borders-reference.png");
    const SIZE_LIMITS: &str = include_str!("../tests/fixtures/block-size-limits.html");
    const SIZE_LIMITS_REFERENCE: &[u8] =
        include_bytes!("../tests/fixtures/block-size-limits-reference.png");
    // The `block.html` algorithm profile that `block-profile-reference.png`
    // was rendered from is no longer in the tree, so that comparison is gone.

    #[test]
    fn local_and_redirected_url_match_cpp_png_bytes() {
        crate::test_thread::run(local_and_redirected_url_body);
    }
    fn local_and_redirected_url_body() {
        svg_profile_exports_shape_fragments();
        generated_after_clears_nested_floats_like_cpp_reference();
        let plain = "<html><body><div style='width:40px;height:20px;background:#123456'></div></body></html>";
        let hidden = "<html><body><div style='display:none;width:200px;height:200px;background:#ff0000'></div><div style='width:40px;height:20px;background:#123456'></div></body></html>";
        let contents = "<html><body><section style='display:contents'><div style='width:40px;height:20px;background:#123456'></div></section></body></html>";
        let reference = RenderHtml(plain, 100, 80);
        assert_eq!(RenderHtml(hidden, 100, 80), reference);
        assert_eq!(RenderHtml(contents, 100, 80), reference);
        assert_eq!(RenderHtml(HTML, 400, 320), REFERENCE);
        assert_eq!(RenderHtml(VARIANT, 320, 240), VARIANT_REFERENCE);
        assert_eq!(
            RenderHtml(DEFAULT_MARGIN, 280, 180),
            DEFAULT_MARGIN_REFERENCE
        );
        assert_eq!(RenderHtml(SELECTOR, 240, 170), SELECTOR_REFERENCE);
        assert_eq!(RenderHtml(INLINE_STYLE, 260, 180), INLINE_STYLE_REFERENCE);
        assert_eq!(RenderHtml(SIDE_BORDERS, 180, 170), SIDE_BORDERS_REFERENCE);
        assert_eq!(RenderHtml(SIZE_LIMITS, 240, 230), SIZE_LIMITS_REFERENCE);
        let css = HTML
            .split_once("<style>")
            .unwrap()
            .1
            .split_once("</style>")
            .unwrap()
            .0
            .to_owned();
        let linked_html = "<!doctype html><html><head><link rel=stylesheet href=../assets/site.css></head><body><div class=frame><div class=top></div><div class=bottom></div></div></body></html>";
        let linked_html_url = "<!doctype html><html><head><base href=/assets/><link rel=icon href=data:,><link rel=stylesheet href=site.css></head><body><div class=frame><div class=top></div><div class=bottom></div></div></body></html>";
        let directory =
            std::env::temp_dir().join(format!("layoutng-block-file-test-{}", std::process::id()));
        std::fs::create_dir_all(directory.join("nested")).unwrap();
        std::fs::create_dir_all(directory.join("assets")).unwrap();
        std::fs::write(directory.join("nested/page.html"), linked_html).unwrap();
        std::fs::write(directory.join("assets/site.css"), &css).unwrap();
        assert_eq!(
            RenderFile(&directory.join("nested/page.html"), 400, 320).unwrap(),
            REFERENCE
        );
        std::fs::remove_dir_all(&directory).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            for _ in 0..3 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = [0_u8; 2048];
                let size = stream.read(&mut request).unwrap();
                let request = std::str::from_utf8(&request[..size]).unwrap();
                let path = request.split_ascii_whitespace().nth(1).unwrap();
                let response = match path {
                    "/start" => "HTTP/1.1 302 Found\r\nLocation: /nested/page.html\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned(),
                    "/nested/page.html" => format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{linked_html_url}", linked_html_url.len()),
                    "/assets/site.css" => format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{css}", css.len()),
                    _ => panic!("unexpected URL {path}"),
                };
                stream.write_all(response.as_bytes()).unwrap();
            }
        });
        let png = RenderUrlWithOptions(
            &format!("http://127.0.0.1:{port}/start"), 400, 320,
            &crate::test_thread::network_platform(),
        ).unwrap();
        server.join().unwrap();
        assert_eq!(png, REFERENCE);
    }
}

#[cfg(test)]
mod grid_layout_tests;

#[cfg(test)]
mod streaming_page_tests;

#[cfg(test)]
mod viewport_font_tests;

#[cfg(test)]
mod location_navigation_tests;
