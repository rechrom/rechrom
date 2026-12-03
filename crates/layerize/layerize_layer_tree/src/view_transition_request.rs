// Source: cc/view_transition/view_transition_request.h:27-124;
//         cc/view_transition/view_transition_request.cc:37-130.
//! cc::ViewTransitionRequest, a shared cc owner: Blink creates it on the main
//! thread (LayerTreeHost::AddViewTransitionRequest, carried by
//! CommitState::view_transition_requests), the impl LayerTreeHostImpl reads
//! it and builds its viz::CompositorFrameTransitionDirective. The impl
//! tree / metadata facets are implemented impl-side on this owner.
use super::{geometry::RectF, property_types::ViewTransitionElementResourceId};
use compositor_values::display_color_spaces::RasterDisplayColorSpaces;
use std::{
    collections::{BTreeMap, HashMap},
    sync::atomic::{AtomicU32, Ordering},
};
use viz_common::{
    compositor_frame_metadata::{
        SharedTransitionElement, TransitionDirective, TransitionDirectiveType,
    },
    draw_quad::RenderPassId,
    ViewTransitionToken,
};

/// ViewTransitionRequest::ViewTransitionContentRectMap
/// (view_transition_request.h:34).
pub type ViewTransitionElementResourceRects = HashMap<ViewTransitionElementResourceId, RectF>;
/// ViewTransitionRequest::ViewTransitionCaptureCallback
/// (view_transition_request.h:35-36).
pub type ViewTransitionCaptureCallback =
    Box<dyn FnOnce(&ViewTransitionElementResourceRects) + Send + Sync>;

// Source: view_transition_request.cc:37.
static s_next_sequence_id_: AtomicU32 = AtomicU32::new(1);

/// Source: view_transition_request.h:27-124.
pub struct ViewTransitionRequest {
    type_: TransitionDirectiveType,
    transition_token_: ViewTransitionToken,
    maybe_cross_frame_sink_: bool,
    commit_callback_: Option<ViewTransitionCaptureCallback>,
    sequence_id_: u32,
    capture_resource_ids_: Vec<ViewTransitionElementResourceId>,
    delay_layer_tree_view_deletion_: bool,
}

impl ViewTransitionRequest {
    // Source: view_transition_request.cc:40-50.
    pub fn CreateCapture(
        transition_token: ViewTransitionToken,
        maybe_cross_frame_sink: bool,
        capture_ids: Vec<ViewTransitionElementResourceId>,
        commit_callback: Option<ViewTransitionCaptureCallback>,
        delay_layer_tree_view_deletion: bool,
    ) -> Box<Self> {
        Box::new(Self::new(
            TransitionDirectiveType::kSave,
            transition_token,
            maybe_cross_frame_sink,
            capture_ids,
            commit_callback,
            delay_layer_tree_view_deletion,
        ))
    }
    // Source: view_transition_request.cc:53-61.
    pub fn CreateAnimateRenderer(
        transition_token: ViewTransitionToken,
        maybe_cross_frame_sink: bool,
        delay_layer_tree_view_deletion: bool,
    ) -> Box<Self> {
        Box::new(Self::new(
            TransitionDirectiveType::kAnimateRenderer,
            transition_token,
            maybe_cross_frame_sink,
            Vec::new(),
            None,
            delay_layer_tree_view_deletion,
        ))
    }
    // Source: view_transition_request.cc:64-71.
    pub fn CreateRelease(
        transition_token: ViewTransitionToken,
        maybe_cross_frame_sink: bool,
        delay_layer_tree_view_deletion: bool,
    ) -> Box<Self> {
        Box::new(Self::new(
            TransitionDirectiveType::kRelease,
            transition_token,
            maybe_cross_frame_sink,
            Vec::new(),
            None,
            delay_layer_tree_view_deletion,
        ))
    }
    // Source: view_transition_request.cc:73-88.
    fn new(
        type_: TransitionDirectiveType,
        transition_token: ViewTransitionToken,
        maybe_cross_frame_sink: bool,
        capture_ids: Vec<ViewTransitionElementResourceId>,
        commit_callback: Option<ViewTransitionCaptureCallback>,
        delay_layer_tree_view_deletion: bool,
    ) -> Self {
        debug_assert!(type_ == TransitionDirectiveType::kSave || commit_callback.is_none());
        Self {
            type_,
            transition_token_: transition_token,
            maybe_cross_frame_sink_: maybe_cross_frame_sink,
            commit_callback_: commit_callback,
            sequence_id_: s_next_sequence_id_.fetch_add(1, Ordering::Relaxed),
            capture_resource_ids_: capture_ids,
            delay_layer_tree_view_deletion_: delay_layer_tree_view_deletion,
        }
    }

    // Source: view_transition_request.h:70-72.
    pub fn TakeFinishedCallback(&mut self) -> Option<ViewTransitionCaptureCallback> {
        self.commit_callback_.take()
    }

    // Source: view_transition_request.cc:92-130.
    pub fn ConstructDirective(
        &self,
        shared_element_render_pass_id_map: &BTreeMap<ViewTransitionElementResourceId, RenderPassId>,
        display_color_spaces: &RasterDisplayColorSpaces,
        delay_layer_tree_view_deletion: bool,
    ) -> TransitionDirective {
        let directive = |kind, shared_elements, display_color_spaces, delay| TransitionDirective {
            transition_token: self.transition_token_,
            maybe_cross_frame_sink: self.maybe_cross_frame_sink_,
            sequence_id: self.sequence_id_,
            kind,
            shared_elements,
            display_color_spaces,
            delay_layer_tree_view_deletion: delay,
        };
        match self.type_ {
            TransitionDirectiveType::kRelease => {
                debug_assert!(self.capture_resource_ids_.is_empty());
                return directive(
                    TransitionDirectiveType::kRelease,
                    Vec::new(),
                    RasterDisplayColorSpaces::default(),
                    delay_layer_tree_view_deletion,
                );
            }
            TransitionDirectiveType::kAnimateRenderer => {
                debug_assert!(self.capture_resource_ids_.is_empty());
                return directive(
                    TransitionDirectiveType::kAnimateRenderer,
                    Vec::new(),
                    RasterDisplayColorSpaces::default(),
                    delay_layer_tree_view_deletion,
                );
            }
            TransitionDirectiveType::kSave => {}
        }
        let shared_elements = self
            .capture_resource_ids_
            .iter()
            .map(|capture_resource_id| SharedTransitionElement {
                render_pass_id: shared_element_render_pass_id_map
                    .get(capture_resource_id)
                    .cloned()
                    .unwrap_or_default(),
                view_transition_element_resource_id: capture_resource_id.clone(),
            })
            .collect();
        // CreateSave takes the request's own delay_layer_tree_view_deletion_
        // (view_transition_request.cc:126-129).
        directive(
            TransitionDirectiveType::kSave,
            shared_elements,
            display_color_spaces.clone(),
            self.delay_layer_tree_view_deletion_,
        )
    }

    // Source: view_transition_request.h:83.
    pub fn sequence_id(&self) -> u32 {
        self.sequence_id_
    }
    // Source: view_transition_request.h:88.
    pub fn r#type(&self) -> TransitionDirectiveType {
        self.type_
    }
    pub fn IsSave(&self) -> bool {
        self.type_ == TransitionDirectiveType::kSave
    }
    pub fn IsAnimateRenderer(&self) -> bool {
        self.type_ == TransitionDirectiveType::kAnimateRenderer
    }
    // Source: view_transition_request.h:93.
    pub fn token(&self) -> ViewTransitionToken {
        self.transition_token_
    }
    // Source: view_transition_request.h:95.
    pub fn maybe_cross_frame_sink(&self) -> bool {
        self.maybe_cross_frame_sink_
    }
    // Source: view_transition_request.h:97-100.
    pub fn capture_resource_ids(&self) -> &[ViewTransitionElementResourceId] {
        &self.capture_resource_ids_
    }
    // Source: view_transition_request.h:102-104.
    pub fn delay_layer_tree_view_deletion(&self) -> bool {
        self.delay_layer_tree_view_deletion_
    }
}
