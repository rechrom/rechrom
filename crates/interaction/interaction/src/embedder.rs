//! Page topic: the embedder services and values of the Page's LocalFrame,
//! LocalFrameView, WebFrameWidget and ChromeClient implementation. Blink
//! calls these classes directly inside one target; here the Page implements
//! the traits (each an embedder service or an upward facet of a Blink
//! virtual class) and builds the values. One submodule per Blink area.
//!
//! Each item is listed by name; this topic never re-exports a whole crate.

pub use interaction_input::host::input_preferences::{
    DragPreferences, InputPreferences, KeyBindings, KeyboardPreferences, ScrollPreferences,
};

/// DragController and DataTransfer values of a system drag the embedding starts or
    /// receives (core/page/drag_controller.cc, drag_image.cc; core/clipboard).
pub mod drag {
    pub use interaction_default::core::page::drag_image;
    pub use interaction_default::core::page::drag_controller::{
        DragOverlay, SystemDragRequest, SystemDragSupport,
    };
    pub use interaction_event_dispatch::core::clipboard::data_transfer::{
        DragImageBitmap, WebDragData,
    };
}

/// The file chooser ChromeClient::OpenFileChooser opens for a file input
/// and its result (blink.mojom FileChooser values, choosers/
/// file_chooser.mojom), and the DevTools probe's answer
/// (probe::FileChooserOpened).
pub mod file_chooser {
    pub use interaction_hit_testing::frame::{
        FileChooserMode, FileChooserParams, FileChooserProbe, FileChooserRequest,
        FileChooserResult, NativeFileInfo,
    };
}

/// The color chooser ChromeClient::OpenColorChooser opens for a color input
/// and the chooser's replies (blink.mojom ColorChooser values,
/// choosers/color_chooser.mojom).
pub mod color_chooser {
    pub use interaction_hit_testing::frame::{
        ColorChooserReply, ColorChooserRequest, ColorSuggestion,
    };
    pub use interaction_output::core::page::color_chooser::{
        SimpleColorToSkColor, SkColorToSimpleColor,
    };
}

/// Editor, FrameSelection, clipboard commands, kill ring and markup
    /// serialization services the embedding implements or reads
    /// (core/editing).
pub mod editing {
    pub use interaction_editing::core::editing::position;
    pub use interaction_editing::core::editing::editing_position_context::{deletion, flat_tree, marker_geometry, movement, position_values, structural_queries};
    pub use interaction_editing::core::editing::commands::clipboard_commands::{
        ClipboardAccessPolicy, ClipboardHost, ClipboardHostError, ClipboardHtml,
        PrimaryClipboardSnapshot,
    };
    pub use interaction_editing::core::editing::editing_behavior::EditingBehaviorType;
    pub use interaction_editing::core::editing::editing_position_context::{
        BeginDisplayLockForcedSelectionForFocus, CaretBoundsForSelectionForFocus,
        CommitLayoutSelectionForFocus, CreateVisibleDOMSelectionForFocus,
        EnclosingTextControlForSelectionForFocus, EndDisplayLockForcedSelectionForFocus,
        NotifyDisplayLockForSelectionChangeForFocus, PreparedEditingGeometry,
        SelectionAtFirstPositionInOrBeforeNodeForFocus,
        VisibleDOMSelectionCoversDocumentForFocus, VisibleDOMSelectionRootEditableElementForFocus,
        VisibleDOMSelectionStartAnchorForFocus, WithEditingPositionQuery, resident_editing_positions,
        IContextMenuQuery, IEditingPositionQuery, IFlatTreeQuery, ITextRangeQuery,
        WithSelectionCommandQuery, CommandQueryError, ISelectionCommandQuery, IVisibleCaretQuery,
    };
    pub use interaction_editing::core::editing::editing_position_context::resident_editing_positions::{
        QueryCaretPosition, QueryPositionForPoint, QuerySelectionContains,
        ResidentEditingPositionQueries,
    };
    pub use interaction_editing::core::editing::element_inner_text::{
        ElementInnerText, InnerTextFacts, InnerTextLayoutFns,
    };
    pub use interaction_editing::core::editing::frame_selection::{
        FrameOwnerSelectionSource, FrameSelectionFeatures, RevealExtentOption,
        SelectFrameElementInParentIfFullySelected, SelectionAlignment, SelectionFocusEffects,
    };
    pub use interaction_editing::ContainsPoint;
    pub use interaction_editing::core::editing::frame_selection_view::FrameSelectionView;
    /// The editing owner of a Document no attached frame Interaction serves.
    pub use crate::editing_unit::DetachedEditingPositions;
    pub use interaction_editing::core::editing::kill_ring::{KillRingPlatform, RequiredKillRingPlatform};
    pub use interaction_editing::{
        DragCaretForSelection, FrameCaretForSelection, SelectionPaintInvalidationNodes,
    };
    pub use interaction_editing::core::editing::local_frame_selection::{
        CurrentDOMSelectionForFocus,
        ISelectionFrameClient, EditingMarkupHost, FrameSelectionHost,
        FrameSelectionSettings, FrameSelectionValue, SelectionTextOverflowOwner,
    };
    pub use interaction_editing::core::editing::{
        editing_utilities::StringWithRebalancedWhitespace, editor::DefaultParagraphElementTag,
        serializers::serialization::TextFragmentContext,
    };
    pub use interaction_editing::core::editing::serializers::markup_export::ResolveUrls;
    pub use interaction_editing::core::editing::serializers::markup_sanitization::{
        MarkupSanitizationHost, MarkupSanitizationLifecycle,
    };
    pub use interaction_editing::core::editing::serializers::selection_markup::{
        FragmentError, MarkupStyleQueries, MarkupWriter, RetainedFragment,
    };
    pub use interaction_editing::core::editing::serializers::markup_export::CreateMarkupOptions;
    pub use interaction_editing::core::editing::serializers::markup_export::SerializationError;
}

/// EventHandler embedding: the LocalFrame / WebFrameWidget services the
    /// EventHandler managers call (core/input, core/frame, core/events input
    /// conversion; AutoscrollController).
pub mod event_handler {
    pub use crate::event_handling_unit::event_handler_frame::PageEventHandlerSubframe;
    pub use crate::event_handling_unit::event_handler_services::EventHandlerTimerKind;
    /// What EventHandler::UpdateCursor did (`PageInputControllers::UpdateCursor`).
    pub use crate::event_handling_unit::CursorUpdate;
    pub use crate::event_handling_unit::keyboard_event_manager::UpdatePasswordCapsLockIndicator;
    pub use crate::event_handling_unit::mouse_autoscroll::{AutoscrollHostEffect, PageMouseAutoscroll};
    pub use crate::event_handling_unit::nonlocated_context_menu_coordinates::{
        NativeContextMenuFrameCoordinates, NativeContextMenuWidgetGeometry,
    };
    pub use crate::native_interaction::WithCurrentInputEvent;
    pub use interaction_event_handling::autoscroll::{
        AutoscrollFrame, AutoscrollLayout, AutoscrollStopServices, PanningCursor,
    };
    pub use interaction_event_handling::FocusedPluginKeyboardState;
    pub use interaction_event_handling::core::input::event_handler::HitTestResult;
    pub use interaction_event_handling::core::input::gesture_manager::GestureScrollableArea;
    pub use interaction_event_handling::core::input::keyboard_event_manager::{
        KeyboardEventManagerState, NativeKeyboardModifiers,
    };
    pub use interaction_event_handling::core::input::mouse_event_manager::MouseEventManagerState;
}

/// Event identities the embedding names beside the `events` topic
    /// (EventDispatchUnit event types; core/fileapi blob URL tokens).
pub mod events {
    pub use crate::event_dispatch_unit::event::{EventType, NextEventIdentity};
    pub use interaction_event_dispatch::core::fileapi::blob_url_registry::BlobURLToken;
}

/// FocusController and focus navigation services (core/page/
    /// focus_controller.cc, core/frame/local_frame focus host).

/// The borrowed per-query LocalFrameView ([`frame::FrameView`]) the embedder
/// builds under the Document lease, the frame tree it is reached through,
/// the one [`frame::FrameHost`] (lifecycle, view, Layout mutation, scroll
/// routing, editing style, drag-image paint) and the outward ChromeClient /
/// LocalFrameClient / FrameScheduler (core/frame local_frame_view.cc,
/// core/page frame_tree.h and chrome_client.h, local_frame_client.h,
/// frame_scheduler.h).
pub mod frame {
    pub use crate::frame_host::{
        CaretQuery, FocusNavigationNode, FocusQuery, HitPositionSource, IFrameQueryProvider, ISelectionTextQuery,
        QueryRequest, ReadingFlowItem, SelectionQuery,
        AssertNoFrameViewOpen, ChromeClient, DragImageRequest, DragImageResult,
        EditingStyleAnswer, EditingStyleQuery, FrameClients, FrameHost, FrameHostBinding, FrameMutation, ScrollIntoView, ScrollQuery,
        FrameRef, FrameScheduler, FrameTask, FrameTaskHandle, FrameTaskType,
        FrameTreeChildFrames, FrameView, FrameViewError, FrameViewLifecycle,
        FrameViewProof, FrameViewScope, FrameViewState, InteractionFrameId, IsFrameViewOpen,
        LifecycleTarget, PageViewState, PaintedDragImage, ScrollOffsetMutation,
        ScrollbarPaintInvalidation, WidgetScreenGeometry,
    };

    /// The frame's four upward doors (R9): the only Interaction traits the
    /// embedder implements once the older per-area traits are gone —
    /// [`doors::FrameHost`] (frame tree, lifecycle, view, owner mutations),
    /// [`doors::ChromeClient`] (chrome_client.h), [`doors::LocalFrameClient`]
    /// (local_frame_client.h) and [`doors::FrameScheduler`]
    /// (frame_scheduler.h) — with what `InteractionEngine::Attach` takes
    /// ([`doors::FrameAttachment`]), the Page's one output sink and the
    /// values the doors carry. The older `frame::{ChromeClient,
    /// FrameScheduler}` are deprecated until the slices move off them.
    pub mod doors {
        pub use crate::frame_attachment::{FrameAttachment, PageOutputSink};
        pub use interaction_default::core::frame::local_frame_client::LocalFrameClient;
        pub use interaction_hit_testing::frame::{
            ChromeClient, ClipboardAccessPolicy, ClipboardHostError, ClipboardHtml,
            CursorScreenInfo, EditingBehaviorType, FocusType, FrameHost, FrameScheduler,
            FrameTaskHandle, FrameTaskType, InteractionTextSettings, PrimaryClipboardSnapshot,
            ResidentCursorHostMetrics, ScrollOffsetMutation, ScrollbarGesture,
            ScrollbarPaintInvalidation, SystemDragRequest, SystemDragSupport,
        };
    }
}
/// Page validation overlay, control queries and accessibility notifications.
pub use interaction_default::validation;

pub mod focus {
    pub use interaction_hit_testing::frame::focus::{FocusNavigationNode, GridQuery, GridResult};
    pub use interaction_focus::core::page::focus_navigation_owner::QueryGridFocusgroup;
    pub use crate::focus_unit::FocusDocumentEventTarget;
    pub use interaction_default::public::mojom::input::focus_type::FocusType;
    pub use interaction_focus::core::page::focus_controller::{
        FocusController, FocusDispatchScope, FocusDocumentRef, FocusFrameRef, FocusPage,
    };
}

/// FormController, select-control and temporal-input services
    /// (core/html/forms).
pub mod forms {
    pub use interaction_default::{FormStateTaskRunner, IFormHistoryController};
    pub use interaction_default::core::html::forms::html_form_element::SubmitMethod;
    pub use interaction_default::default_actions_unit::select_control::{
        SelectControlHost,
    };
    pub use interaction_default::default_actions_unit::temporal_input_locale::TemporalInputLocaleData;
}

/// Hit testing and cursor queries over the resident fragments the
    /// embedding prepares (core/layout hit_test_*, core/page/touch_adjustment).
pub mod hit_test {
    pub use crate::hit_testing_unit::cursor::{
        CursorScreenInfo, ResidentCursorError, ResidentCursorHostMetrics, ResidentCursorImageFailure,
    };
    pub use interaction_hit_testing::{ITouchAdjustmentClient, TraversalHitResult};
    pub use interaction_hit_testing::prepared::{PreparedHitTest, WithPreparedHitTest};
    pub use interaction_hit_testing::resident::dom_nodes::ResidentDOMNodes;
    pub use crate::hit_testing_unit::pointer_hit_test::{
        FramePointerFrame, FramePointerGeometry, InteractionTextSettings, PointerGeometryError,
        PointerHit, PointerHitResult,
    };
    pub use interaction_hit_testing::core::layout::hit_test_location::HitTestLocation;
    pub use interaction_hit_testing::core::layout::hit_test_phase::HitTestPhase;
    pub use interaction_hit_testing::core::paint::fragment_flags::{FragmentFlags, ItemFlags, ItemKind};
    pub use interaction_hit_testing::resident::{ResidentFragment, ResidentFragmentItem, ResidentLayer};
    pub use interaction_hit_testing::core::layout::hit_test_request::RequestType;
    pub use interaction_hit_testing::core::layout::hit_test_result::{
        CaretPositionQuery, HitTestNode, HitTestPositionAnchor, HitTestPositionData,
        HitTestResultRequest, HitTestTextAffinity, NodeSet,
    };
    pub use interaction_hit_testing::core::layout::layout_embedded_content_hit_test::{
        ChildFrameHitTestResult, LocalChildFrameFacts, LocalChildFrameHitTest,
    };
    pub use interaction_hit_testing::core::layout::layout_view::LayoutViewHitTestState;
    pub use interaction_hit_testing::core::layout::native_hit_test::NativeHitTestRequiredPort;
    pub use interaction_hit_testing::touch_adjustment;
    pub use interaction_hit_testing::core::page::touch_adjustment::TouchAdjustmentCandidateType;
    pub use interaction_hit_testing::resident::child_frame_query::{
        LocalChildFrameIdentity, PreparedLocalChildFrameQueries,
    };
    pub use interaction_hit_testing::resident::layout_view_query::{
        PreparedLayoutViewLifecycle, PreparedResidentLayoutView,
    };
    pub use interaction_hit_testing::resident::query_services::{
        ResidentQueryError, ResidentQueryServices, ResidentQueryViewport,
    };
}

/// LocalFrame navigation: anchor navigation, FrameLoadRequest,
    /// FrameNavigationLifecycle, NavigationPolicy and the NavigateEvent dispatch
    /// the embedding hosts (core/html, core/loader, core/navigation_api).
pub mod navigation {
    pub use interaction_default::bindings::core::v8::script_promise::ScriptInvocation;
    pub use interaction_default::core::frame::local_frame_navigation::{
        CanNavigate, LocalFrameNavigationContext, NavigationBlockedReason, NavigationDestination,
        NavigationError,
    };
    pub use interaction_default::core::html::{anchor_element_utils, html_anchor_element};
    pub use interaction_default::core::html::anchor_element_utils::{
        DownloadNavigateEventParams, NavigateDispatchResult,
    };
    pub use interaction_default::core::loader::frame_load_request::{
        ClientNavigationReason, FrameLoadRequest, FrameLoadRequestEnvironment, FrameNavigationTarget,
        NavigationInitiator, TriggeringEventInfo,
    };
    pub use interaction_default::core::loader::frame_navigation_lifecycle::{
        FrameNavigationDisabler, FrameNavigationLifecycle, ShouldPerformFragmentNavigation,
    };
    /// The source frame's dispatcher a form navigation's preparation
    /// dispatches readystatechange through (FrameLoader::CancelParsing).
    pub use interaction_default::default_actions_unit::DefaultActionsHost;
    pub use interaction_default::core::loader::navigation_policy::{
        CurrentInputNavigationModifiers, NavigationEventModifiers, NavigationPolicy,
    };
    pub use interaction_default::core::loader::resource_request::{
        FetchCacheMode, ReferrerPolicy, RequestContext, RequestorOrigin, ResourceRequest,
    };
    pub use interaction_default::core::navigation_api::{navigate_event_dispatch_params, navigation_api};
    pub use interaction_default::core::navigation_api::navigate_event::{
        NavigateEventTask,
    };
    pub use interaction_default::core::navigation_api::navigation_api::CancelNavigationReason;
}

/// Popover / dialog / CloseWatcher lifecycle services
    /// (core/html popover and dialog, closewatcher).
pub mod popup {
    pub use interaction_default::popup::PointerDomError;
    /// The `<select>` menu-list popup ChromeClient::OpenPopupMenu opens as an
    /// embedder Page (core/html/forms/internal_popup_menu.cc values).
    pub use interaction_hit_testing::frame::{
        PopupMenuAnchor, PopupMenuClose, PopupMenuItem, PopupMenuItemType, PopupMenuRequest,
        PopupMenuShowEventType,
    };
}

/// LocalFrame scroll owners, ScrollManager and scrollbar values
    /// (core/scroll, core/input/scroll_manager.cc).
pub mod scroll {
    pub use interaction_hit_testing::frame::ScrollbarPaintInvalidation;
    pub use interaction_scrolling::core::scroll::frame_scrollbars::ScrollbarTimerKind;
    pub use interaction_scrolling::core::frame::local_frame_scroll::{
        FrameScrollDoors, LocalFrameScrollOwners, SetProgrammaticScrollOffset,
    };
    pub use interaction_scrolling::core::input::mouse_wheel_event_manager::MouseWheelFeatures;
    pub use interaction_scrolling::core::input::scroll_manager::{
        ScrollAutoscrollController, ScrollDirection, ScrollGranularity,
        ScrollKeyboardEventManager, ScrollSourceType,
    };
    pub use interaction_scrolling::core::scroll::programmatic_scroll_animator::{
        ProgrammaticScrollAnimatorRegistry, ProgrammaticScrollRequest,
    };
    pub use interaction_scrolling::core::scroll::scroll_animator::UserScrollAnimatorRegistry;
    pub use interaction_scrolling::core::scroll::scrollbar::{ScrollbarGesture, ScrollbarThumbUse};
}

/// Event timing, layout-shift input and page-zoom values
    /// (core/timing, core/layout/layout_shift_tracker.cc, WebViewZoom).
pub mod timing {
    pub use interaction_default::core::exported::web_view_zoom::{
        PageScaleSettings, ViewportFacts, WebViewZoom,
    };
    pub use interaction_default::core::layout::layout_shift_tracker::LayoutShiftInputTracker;
    pub use interaction_event_timing::event_timing::NavigationEventTiming;
    pub use interaction_event_timing::widget_presentation_timing::{
        PresentationTimeCallback, WidgetPresentationTiming,
    };
    pub use interaction_event_timing::window_performance::{
        PresentationTimeRequest, PresentationTimingDetails,
    };
}

pub use crate::engine::lifecycle::{IInteractionEngine, PageInteractionQueries};
pub use interaction_scrolling::core::frame::local_frame_scroll::TimeTicks as InteractionTimeTicks;

/// Per-Page interaction engines and their borrowed frame context.
pub use crate::engine::components;
pub use crate::event_dispatch_unit::{DocumentDefaultActions, DocumentEventEngine, DocumentEventRegistration, DocumentEvents};
