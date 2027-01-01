//! [`FrameView`]: Blink's LocalFrameView with its Document, LayoutView,
//! PaintLayers and StyleEngine as core/input, core/editing and core/page read
//! them directly (local_frame_view.h, layout_view.h, document.h). Built by
//! the embedder for one query under the Document lease, lent to a closure,
//! never stored. It holds shared borrows only.
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::Arc;

use super::frame_host::FrameHost;
use super::{FrameViewScope, InteractionFrameId};
use interaction_output::core::editing::editing_behavior::InteractionTextSettings;
use interaction_output::core::input::cursor_values::{CursorScreenInfo, SizeF};
use crate::core::dom::node::InteractionDocument;
use crate::core::layout::layout_view::LayoutViewHitTestState;
use crate::resident::editing_positions::ResidentEditingPositionQueries;

/// Why a frame's view (or a door over it) is unavailable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameViewError {
    /// The frame detached, or its Document was replaced since the caller
    /// named it (FrameTree generation / LocalFrame::GetDocument check).
    Detached,
    /// An owner the view borrows is mutably borrowed up the stack (the DOM is
    /// being changed, Layout or Style is updating): the read is refused
    /// instead of panicking (`HeldDocumentLease::TryNew` contract).
    Busy,
    /// The frame has no resident LayoutView / layout result to read.
    NoLayout,
    /// A lifecycle door could not bring the frame to its target.
    Lifecycle,
}

/// LocalFrameView facts (local_frame_view.h), one Copy value per view.
#[derive(Clone, Copy, Debug)]
pub struct FrameViewState {
    /// Frame::IsOutermostMainFrame / IsLocalRoot (one local root per Page).
    pub is_main_frame: bool,
    /// Frame::IsAttached.
    pub attached: bool,
    /// LocalFrame::View() is not null.
    pub has_view: bool,
    /// LocalFrameView::DidFirstLayout.
    pub did_first_layout: bool,
    /// LocalFrameView::LifecycleUpdatesActive.
    pub lifecycle_updates_active: bool,
    /// LocalFrameView::ShouldThrottleRendering.
    pub should_throttle_rendering: bool,
    /// LocalFrameView::Size (a child view's frame rect size; the main view's
    /// is the Page's available size).
    pub size: ::gfx::Size,
    /// The frame's Document generation (bumped when a navigation replaces
    /// the frame's Document); re-validated by every nested view.
    pub generation: u64,
    /// The local root's frame identity (LocalFrame::LocalFrameRoot).
    pub local_root: InteractionFrameId,
    /// The LocalFrameView's prepared layout revision (the hit-test cache key
    /// LayoutView::HitTestNoLifecycleUpdate compares).
    pub prepared_revision: u64,
    /// The frame's device pixel ratio (LocalFrame::DevicePixelRatio, from
    /// Layout's FrameEnvironment; the main frame shares the Page's).
    pub device_pixel_ratio: f64,
    /// The frame's layout zoom (LocalFrame::LayoutZoomFactor, from Layout's
    /// FrameEnvironment).
    pub layout_zoom_factor: f64,
    /// LocalFrameView::Size in LayoutUnits as EventHandler's
    /// HitTestResultInFrame intersects it (event_handling_util.cc:25-45):
    /// the main view's is the Page's available size, a child view's its
    /// frame rect size.
    pub physical_size: foundation::PhysicalSize,
    /// LocalFrameView::NeedsOcclusionTracking (IntersectionObserver v2 on
    /// this frame).
    pub needs_occlusion_tracking: bool,
    /// LocalFrameView::rect_in_parent_stable_since_ (TimeTicks internal
    /// value), for RectInParentIsStable (local_frame_view.cc).
    pub rect_in_parent_stable_since: i64,
    /// LocalFrameView::rect_in_parent_stable_since_for_iov2_.
    pub rect_in_parent_stable_since_for_iov2: i64,
    /// When the cursor update re-selects the cursor (event_handler.cc
    /// UpdateCursor / CursorUpdateTimerFired, scheduled by
    /// LayoutObject::StyleWillChange on a cursor change, layout_object.cc:
    /// 3417-3424): the frame's sequence, its Document and the frames' count
    /// of cursor-change requests. An update whose key and point are
    /// unchanged keeps the cursor. None when the tree is not clean.
    pub cursor_cache_key: Option<(u64, u64, u64)>,
}

/// The local root widget's screen placement (WebFrameWidgetImpl's screen
/// rects and Blink-to-DIP scale), for the non-located context menu.
#[derive(Clone, Copy, Debug)]
pub struct WidgetScreenGeometry {
    pub screen_origin_dip: ::gfx::Point,
    pub blink_to_dip_scale: f32,
}

/// The Page, WebViewImpl and VisualViewport values a frame reaches through
/// LocalFrame::GetPage (page.h, visual_viewport.h, web_view_impl.h). One
/// value per Page view; every frame's view lends the same one.
#[derive(Clone, Debug)]
pub struct PageViewState {
    /// VisualViewport::Scale (the page scale factor).
    pub page_scale: f32,
    /// VisualViewport::GetScrollOffset, in root-frame coordinates.
    pub visual_viewport_offset: ::gfx::Vector2dF,
    /// Origin in widget pixels, before page scale or scrolling.
    pub visual_viewport_origin_y: f32,
    /// Whether the page scale can change (WebViewImpl minimum != maximum
    /// page scale): VisualViewport::VisibleRect is the visible rect then.
    pub page_scalable: bool,
    /// VisualViewport::Size (the outermost main frame's widget size, DIPs
    /// scaled by the device scale), for VisibleRect.
    pub visual_viewport_size: ::gfx::Size,
    /// FocusController::IsFocused.
    pub page_focused: bool,
    /// ChromeClient can schedule an animation frame (a BeginFrame source is
    /// attached to the local root's widget).
    pub has_begin_frame_source: bool,
    /// Page::GetSettings's Settings::GetScrollAnimatorEnabled (WebPreferences
    /// enable_scroll_animator; settings.json5 initial true).
    pub scroll_animator_enabled: bool,
    /// WebViewClient::AcceptsLoadDrops.
    pub accepts_load_drops: bool,
    /// The local root widget's screen placement, when known.
    pub widget_screen: Option<WidgetScreenGeometry>,
    /// The outermost main frame's widget size in physical pixels (the Page's
    /// available size times its layout zoom, rounded): VisualViewport::Size
    /// as the non-located context menu reads it (event_handler.cc
    /// ShowNonLocatedContextMenu), whether or not the page scale can change.
    pub widget_viewport_size: ::gfx::Size,
    /// ChromeClient::GetScreenInfo and the preferred color scheme SelectCursor
    /// reads (event_handler.cc:668-687); None until the native widget
    /// installs its cursor metrics.
    pub cursor_screen_info: Option<CursorScreenInfo>,
    /// The native cursor size in DIP (render_widget_host_view_base.cc
    /// GetScreenInfo cursor size), when the widget reported one.
    pub system_cursor_size_dip: Option<SizeF>,
    /// Page::GetSettings's editing behavior and the platform UI locale
    /// (Settings::GetEditingBehaviorType, Platform::DefaultLocale); None
    /// while the embedder installed none.
    pub text_settings: Option<InteractionTextSettings>,
    /// VisualViewport::MaximumScrollOffset (visual_viewport.cc), as the
    /// middle-click autoscroll reads it.
    pub visual_viewport_max_scroll_offset: ::gfx::Vector2dF,
}

impl Default for PageViewState {
    fn default() -> Self {
        Self {
            page_scale: 1.0,
            visual_viewport_offset: ::gfx::Vector2dF::default(),
            visual_viewport_origin_y: 0.,
            page_scalable: false,
            visual_viewport_size: ::gfx::Size::default(),
            page_focused: false,
            has_begin_frame_source: false,
            scroll_animator_enabled: true,
            accepts_load_drops: false,
            widget_screen: None,
            widget_viewport_size: ::gfx::Size::default(),
            cursor_screen_info: None,
            system_cursor_size_dip: None,
            text_settings: None,
            visual_viewport_max_scroll_offset: ::gfx::Vector2dF::default(),
        }
    }
}

/// Proof that a view was built under the frame Document's lease and inside
/// a [`FrameViewScope`]; only [`FrameViewProof::new`] makes one.
#[derive(Clone, Copy)]
pub struct FrameViewProof<'v> {
    _lease: PhantomData<&'v ()>,
}

impl<'v> FrameViewProof<'v> {
    /// `lease` is the frame Document's open lease (LayoutObject::GetNode
    /// reads the live node through it); `scope` marks the view open.
    pub fn new(
        _lease: &'v ::layout::lifecycle::HeldDocumentLease<'_>,
        _scope: &'v FrameViewScope,
    ) -> Self {
        Self {
            _lease: PhantomData,
        }
    }
}

/// Frame consumers can query or iterate. The native adapter alone opens
/// the cursor needed by the layer and fragment traversals.
pub struct FrameLayout<'v>(pub(super) &'v dyn ::layout::lifecycle::ILayoutEngine);

impl<'v> From<&'v dyn ::layout::lifecycle::ILayoutEngine> for FrameLayout<'v> {
    fn from(engine: &'v dyn ::layout::lifecycle::ILayoutEngine) -> Self {
        Self(engine)
    }
}

impl<'v> FrameLayout<'v> {
    pub fn Query(&self) -> ::layout::queries::LayoutQuery<'v> {
        self.0.Query()
    }
    pub fn Pointer(&self) -> &'v dyn ::layout::queries::pointer::PointerQueries {
        self.0.Pointer()
    }
    pub fn Scroll(&self) -> ::layout::queries::ScrollView<'v> {
        self.0.Scroll()
    }
    pub fn EventRegistry(&self) -> &'v dyn ::layout::queries::event_registry::EventRegistryQueries {
        self.0.EventRegistry()
    }
    pub fn Fragments(&self) -> Option<::layout::result::FragmentTree<'_>> {
        self.0.Fragments()
    }
}

/// One frame's borrowed, read-only view. Built by the embedder
/// (`FrameHost::WithFrameView`, `FrameHost::WithFrame`) for one query;
/// reachable only inside that closure.
pub struct FrameView<'v> {
    /// LocalFrame identity.
    pub frame: InteractionFrameId,
    /// The frame Document's owner (Blink's Document); shared-borrowable for
    /// as long as the view lives.
    pub document: &'v InteractionDocument,
    /// The same Document, borrowed shared for the view's lifetime.
    pub dom: &'v ::dom::DOM,
    /// LocalFrameView's LayoutView and resident LayoutObjects
    /// (`Query()`, `Pointer()`, `EventRegistry()`, `Fragments()`).
    /// Mutation goes through `FrameMutation::Layout`, never through this.
    pub layout: FrameLayout<'v>,
    /// The Page's PaintLayers and committed FragmentData (one PaintEngine for
    /// every frame of the local root).
    pub paint: ::paint::queries::PaintQuery<'v>,
    /// Document::GetStyleEngine as Element flags and computed-style readers
    /// reach it (read only).
    pub style: ::style::queries::StyleQuery<'v>,
    /// LayoutView's hit-test cache.
    pub hit_test: &'v LayoutViewHitTestState,
    /// The frame's resident editing-position queries the hit-test DOM
    /// resolver hands to hit nodes (PositionForPoint, CaretPosition).
    pub editing_positions: Rc<dyn ResidentEditingPositionQueries>,
    /// The platform path hit-test service (Skia in production).
    pub paths: &'v dyn ::paint_shape::path_hit_test::PaintPathHitTestFactory,
    /// The platform native path factory (SVG shapes).
    pub native_paths: Arc<dyn ::foundation::native_path::NativePathFactory>,
    /// LocalFrameView facts.
    pub view: FrameViewState,
    /// Page-level values.
    pub page: &'v PageViewState,
    /// The frame tree's host, for parent/child views (nested `WithFrame`)
    /// and the tree relations (FrameHost's FrameTree methods).
    pub tree: &'v dyn FrameHost,
    pub proof: FrameViewProof<'v>,
}

impl<'v> FrameView<'v> {
    /// LocalFrame::IsMainFrame / IsOutermostMainFrame.
    pub fn IsMainFrame(&self) -> bool {
        self.view.is_main_frame
    }
    /// Frame::IsAttached as EventHandler reads it: the main frame while its
    /// Page holds it and its current Document is active, a child frame while
    /// its frame lifecycle is attached.
    pub fn IsAttached(&self) -> bool {
        if self.view.is_main_frame {
            self.view.has_view
        } else {
            self.view.attached
        }
    }
    /// LocalFrameView::RectInParentIsStable(ForIOv2) of this view and every
    /// ancestor view (local_frame_view.cc): each view's rect has been stable
    /// since before `timestamp` (for IOv2, for at least 500 ms). A view that
    /// cannot be read is not stable.
    pub fn RectInParentIsStable(&self, timestamp: i64, for_iov2: bool) -> bool {
        let stable = if for_iov2 {
            timestamp.saturating_sub(self.view.rect_in_parent_stable_since_for_iov2) >= 500_000
        } else {
            timestamp >= self.view.rect_in_parent_stable_since
        };
        if !stable {
            return false;
        }
        let Some(parent) = self.tree.Parent(self.frame) else {
            return true;
        };
        self.tree
            .ReadFrame(parent, |parent| parent.RectInParentIsStable(timestamp, for_iov2))
            .unwrap_or(false)
    }
    /// Document::Lifecycle().GetState().
    pub fn LifecycleState(&self) -> ::dom::document_lifecycle::LifecycleState {
        self.dom.GetDocument().Lifecycle().GetState()
    }
    /// DocumentLifecycle state >= kPrePaintClean (and not stopping): the
    /// barrier LayoutView::HitTestNoLifecycleUpdate reads.
    pub fn IsPrePaintClean(&self) -> bool {
        let state = self.LifecycleState();
        state >= ::dom::document_lifecycle::LifecycleState::PrePaintClean
            && state < ::dom::document_lifecycle::LifecycleState::Stopping
    }
    /// LayoutView::GetPhysicalFragment(0) and the resident LayoutObjects
    /// behind it, when layout is clean.
    pub fn LayoutOutput(&self) -> Option<::layout::result::LayoutOutput<'v>> {
        self.layout.Query().Output()
    }
    /// LocalFrame::DevicePixelRatio (Layout's FrameEnvironment).
    pub fn DeviceScaleFactor(&self) -> f32 {
        self.view.device_pixel_ratio as f32
    }
    /// LocalFrame::LayoutZoomFactor.
    pub fn LayoutZoomFactor(&self) -> f32 {
        self.view.layout_zoom_factor as f32
    }
    /// VisualViewport::Scale.
    pub fn PageScaleFactor(&self) -> f32 {
        self.page.page_scale
    }
    /// LayoutObject of `node` exists in the resident tree.
    pub fn HasLayoutObject(&self, node: u64) -> bool {
        self.LayoutOutput()
            .is_some_and(|output| output.Node(node).is_some())
    }
    /// Element::ChildrenOrSiblingsAffectedByActive / ByHover
    /// (touch_adjustment.cc:112-114), recorded by the StyleEngine's
    /// selector matching.
    pub fn ChildrenOrSiblingsAffectedByActiveOrHover(&self, node: u64) -> bool {
        self.style
            .ChildrenOrSiblingsAffectedByActiveOrHover(self.dom.GetDocument(), node)
    }
}
