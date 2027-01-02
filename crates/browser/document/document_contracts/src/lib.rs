//! The frame and Window share one document identity. Every borrow refers
//! to the arena selected at commit, including after a navigation.
#![allow(non_snake_case)]

use cssom::CSSStyleSheet;
use dom::{
    dom_mutation::{DOMMutation, DOMMutationError},
    Document, DOM,
};
use layout::values::Offset;
pub use layout_style::style::scroll_enums::mojom::blink::ScrollType;
use std::{
    cell::{Ref, RefCell, RefMut},
    rc::Rc,
};

// The typed DOM-mutation entry and its effect values live in DOM
// (`dom::document_mutation`) so script bindings reach them without this
// assembly-tier owner; re-exported for the Page callers that name them here.
pub use dom::document_mutation::{ConnectedSubtreeRequest, DocumentEffects, ResourceRequest};
use foundation::LifecycleInvalidation;

/// A programmatic or user scroll in the target document's coordinates.
/// Layout owns the offset. Document owns events and invalidation.
#[derive(Clone, Default)]
pub struct ScrollMutation {
    pub target_node_id: u64,
    pub offset: Offset,
    /// Source: mojom::blink::ScrollType. This survives coalescing so the
    /// resident ScrollableArea can distinguish explicit scrolls from layout
    /// side effects and notify the macOS painted-scrollbar animator.
    pub scroll_type: ScrollType,
}

pub use layout::values::PendingScrollUpdate;

/// The scrollers this document's ScrollableAreas moved since the last
/// lifecycle refreshed their paint properties.
#[derive(Default)]
pub struct PendingScrollUpdates {
    pub updates: Vec<PendingScrollUpdate>,
    /// The offsets were reflected from the compositor
    /// (ScrollableArea::DidCompositorScroll): the impl tree already shows
    /// them, so the lifecycle need not re-record Paint to restate them.
    pub compositor_owned: bool,
}

/// State transitions for the document currently owned by a frame. The caller
/// decides when to switch frames. The owner controls writes to its own arena.
pub enum DocumentInput<'a> {
    InitialMain,
    InitialChild {
        parent: &'a Document,
        policy: &'a dom::frame_owner_loading::FrameOwnerPolicy,
    },
    ActivateWindow,
    AttachView,
    RetireView { reuse_window: bool },
    DisconnectFrame(&'a Rc<dyn dom::content_frames::ContentFrameSource>),
    CommitUrl(&'a str),
    EnsureNavigationOrigin(&'a str),
    WillStartLifecycle,
    EndForcedUpdate(dom::persistent_document::DisplayLockForcedScopeHandle),
    PrepareStyle,
    FocusedArea(u64),
    AfterLayout,
    /// Stable node ids from LayoutSelection. The document owns arena lookup.
    InvalidateSelectionPseudo(Vec<u64>),
    /// Image URLs from the current print page margins. Empty on leaving print.
    PageImageSources(Vec<String>),
    PaintedImages(&'a mut dyn Iterator<Item = u64>),
}

/// Document work whose result decides whether the caller has more work
/// to schedule. Layout and resource callbacks never own the mutable tree.
pub enum DocumentUpdate<'a> {
    FinishTopLayer,
    ScrollMarkers(Vec<(usize, Option<usize>)>),
    ResponsiveImages(&'a [(usize, f64)]),
    DisplayLockIntersection { node: u64, intersecting: bool },
    DraggedSubtree {
        node: u64,
        dragged: bool,
        has_layout: &'a dyn Fn(u64) -> bool,
    },
}

pub use layout::mutation::ScrollUpdate;

/// Owned position inputs can cross the document boundary. Borrowed
/// operations such as hit queries or scroll planning stay synchronous.
pub enum ScrollInput {
    Offset(ScrollMutation),
    Compositor(foundation::CompositorElementId, Offset, layout::values::ScrollSourceType),
}

/// A passive change set. An offset request has priority over structural
/// work so input dispatch cannot consume an upcoming tree update. Each
/// request is delivered once, even if the compositor repeats a position.
#[derive(Default)]
#[must_use]
pub struct DocumentLayoutUpdate {
    pub tree_changed: bool,
    /// Fullscreen can change whether the root view accepts user scrolling.
    /// Some(false) restores scrolling. The view supplies its own dimensions.
    pub fullscreen_scroll_block_changed: Option<bool>,
    pub scroll_changed: Option<ScrollInput>,
}

/// A compositor acknowledgement may invalidate paint even without movement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LayoutChanges {
    pub scroll_changed: bool,
    pub scroll_target: Option<u64>,
    pub invalidation: LifecycleInvalidation,
}

/// A new frame or commit adopts the exact arena created for that document.
// Kept: embedders supply their document owner through DocumentEngines.
pub trait IDocumentEngine: 'static {
    /// Attach Node defaults to this Document's event turn. A custom
    /// document can supply a different policy or leave the slot empty.
    fn RegisterDefaultActions(&self, registry: &mut dyn dom::default_actions::DocumentDefaultActionRegistry) {
        registry.RegisterDocumentActions(Rc::new(dom::default_actions::NodeDefaultActionEngine));
    }
    fn for_document(&self, dom: Rc<RefCell<DOM>>) -> Rc<dyn IDocumentEngine>;
    fn UpdateScroll(&self, input: ScrollInput);
    /// Take the next scroll input, or inspect the current tree and fullscreen
    /// inputs on a lifecycle pass. A scroll never forces style or layout.
    fn GetUpdate(&self) -> DocumentLayoutUpdate;
    fn DidScrollOffset(
        &self,
        change: layout::queries::scroll::ScrollOffsetUpdate,
        compositor: bool,
        is_local_root: bool,
    ) -> LifecycleInvalidation;
    fn arena(&self) -> &Rc<RefCell<DOM>>;
    fn Apply(&self, input: DocumentInput<'_>);
    fn Update(&self, update: DocumentUpdate<'_>) -> bool;
    fn AttachFrame(
        &self,
        frame: Rc<dyn dom::content_frames::ContentFrameSource>,
    ) -> Result<(), dom::content_frames::FrameOwnerError>;
    fn BeginForcedUpdate(
        &self,
        node: u64,
        phase: dom::persistent_document::DisplayLockForcedPhase,
        include_self: bool,
    ) -> Option<dom::persistent_document::DisplayLockForcedScopeHandle>;
    fn TakeDisplayLockObservations(&self) -> Vec<(u64, bool)>;
    fn TakeScrollMarkerUpdates(&self) -> Vec<(u64, u64, bool)>;
    fn HasRenderableRoot(&self) -> bool;
    /// CSSStyleSheet::RuleMutationScope. Lend the selected document sheet
    /// synchronously and schedule only actual edits for the next CSSOM commit.
    fn EditStyleSheetRule(
        &self,
        id: u64,
        edit: &mut dyn FnMut(&mut CSSStyleSheet) -> Result<(usize, bool), &'static str>,
    ) -> Result<(usize, usize), &'static str> {
        let mut owner = self.arena().borrow_mut();
        let document = owner.GetDocumentMut();
        let root = document.Root();
        let (position, sheet) = document.StyleSheetsForNodeMut(root)
            .iter_mut()
            .enumerate()
            .find(|(_, sheet)| sheet.Identity() == id)
            .ok_or("Unknown style sheet")?;
        let (rule, changed) = edit(sheet)?;
        if changed {
            document.MarkCSSOMEditsPending();
        }
        Ok((position, rule))
    }

    fn AppendStyleSheet(&self, sheet: CSSStyleSheet) -> DocumentEffects {
        self.AppendStyleSheetTo(self.arena().borrow_mut().GetDocumentMut(), sheet)
    }
    /// The streaming parser lends the live Document while the facade is
    /// swapped out. Use this borrow directly, without borrowing arena().
    fn AppendStyleSheetTo(&self, document: &mut Document, sheet: CSSStyleSheet) -> DocumentEffects;
    /// Finish one external SVG use request. Failed loads have no markup.
    fn DidLoadSVGResourceDocument(
        &self,
        url: &str,
        markup: Option<String>,
    ) -> LifecycleInvalidation;
    fn ApplyAnimationMutation(&self, mutation: animation_data::DocumentMutation)
        -> DocumentEffects;
    fn EnqueueCSSAnimationEvents(
        &self,
        events: Vec<animation_data::CSSAnimationEvent>,
    ) -> LifecycleInvalidation;
    fn ScrollEventTarget(&self, target_node_id: u64) -> Option<u64>;
    fn EnqueueScrollEventForScroller(&self, target_node_id: u64);
    /// Layout already published these offsets during clamping or anchoring.
    /// Retire the corresponding paint work before delivering scroll events.
    fn DidLayoutScroll(&self, scrollers: &[u64]);
    fn HasPendingScrollUpdates(&self) -> bool;
    fn PendingScrollUpdateCount(&self) -> usize;
    fn TakePendingScrollUpdates(&self) -> PendingScrollUpdates;
    fn DropPendingScrollUpdate(&self, node_id: u64);
    fn EnqueueScrollEventForNode(&self, node_id: u64);
    fn HasPendingScrollEvents(&self) -> bool;
    fn TakePendingScrollEvents(&self) -> Vec<u64>;
    fn ApplyDOMMutation(
        &self,
        mutation: &DOMMutation,
    ) -> Result<DocumentEffects, DOMMutationError> {
        self.ApplyDOMMutationInTurn(mutation, None)
    }
    fn ApplyDOMMutationInTurn(
        &self,
        mutation: &DOMMutation,
        turn: Option<&mut dyn dom::node_removal_observer::MutationFocusTurn>,
    ) -> Result<DocumentEffects, DOMMutationError>;
}

// Derive every borrow from one owner. Implementations cannot accidentally
// expose a different arena to script, navigation and lifecycle consumers.
impl dyn IDocumentEngine {
    pub fn Handle(&self) -> Rc<RefCell<DOM>> {
        self.arena().clone()
    }
    pub fn Cell(&self) -> &RefCell<DOM> {
        self.arena()
    }
    pub fn borrow(&self) -> Ref<'_, DOM> {
        self.Cell().borrow()
    }
    pub fn borrow_mut(&self) -> RefMut<'_, DOM> {
        self.Cell().borrow_mut()
    }
}
