//! Values the main half reports to its client from the commit protocol
//! (LayerTreeHostClient::UpdateCompositorScrollState and the
//! cc::ScrollCallbacks notifications PAC installs on the scroll tree).
//! Source: cc/trees/layer_tree_host_delegate.h:97-228,161 (LayerTreeHostClient
//! is LayerTreeHostDelegate at this revision); cc/trees/property_tree.h:583-598.
//! `CompositorScrollState` moved from compositor/src/engine.rs and
//! `PacScrollEffect` from compositor/src/runtime/pac_scroll.rs.
use super::{
    geometry::PointF, input_types::ElementId, scroll_snap_data::TargetSnapAreaElementIds,
    scroll_source_type::ScrollSourceType,
};

/// LayerTreeHostClient::UpdateCompositorScrollState, from the same commit
/// as the preceding scroll deltas. Element/source identities remain native.
#[derive(Clone, Debug)]
pub struct CompositorScrollState {
    pub is_scroll_active: bool,
    pub scroll_latched_element_id: ElementId,
    pub source_type: ScrollSourceType,
    pub done_containers: Vec<ElementId>,
}

#[derive(Clone, Debug)]
pub enum PacScrollEffect {
    DidUpdateCompositorScrollState(CompositorScrollState),
    DidCompositorScroll {
        sequence: u64,
        element: ElementId,
        offset: PointF,
        source: ScrollSourceType,
        snap: Option<TargetSnapAreaElementIds>,
    },
    DidChangeScrollbarsHidden {
        element: ElementId,
        hidden: bool,
    },
}

/// viz::LocalSurfaceId, carried by the LayerTreeHost -> Proxy requests below.
pub use compositor_values::surface_id::LocalSurfaceId;

/// The first parent LocalSurfaceId of a Page widget (Blink's
/// ParentLocalSurfaceIdAllocator::GenerateId with a new embed token,
/// components/viz/common/surfaces/parent_local_surface_id_allocator.cc:74-94),
/// which LayerTreeHost::SetViewportRectAndScale carries. Moved from
/// compositor/src/engine.rs.
pub fn NewParentLocalSurfaceId() -> LocalSurfaceId {
    LocalSurfaceId {
        parent_sequence_number: 1,
        child_sequence_number: 1,
        embed_token: super::values::CreateUnguessableToken().0,
    }
}

/// Proxy calls from LayerTreeHost (cc/trees/layer_tree_host.cc:321-337,
/// 520-547,835-849,877-880), not copied commit/tree state. They are posted in
/// source order to the impl half (ProxyMain -> ProxyImpl).
/// Moved from compositor/src/runtime/main_endpoint.rs.
pub enum MainHostEffect {
    NeedsUpdateLayers,
    NeedsCommit { urgent: bool },
    SaveActiveEventMetrics,
    SetTargetLocalSurfaceId(LocalSurfaceId),
    NewLocalSurfaceIdExpectedWhilePaused,
    UpdateDeferMainFrameUpdate,
}

/// Construction values of the main LayerTreeHost
/// (cc/trees/layer_tree_host.cc:143-182, LayerTreeHost::InitParams): the
/// global-sequence id, property-tree owner, the main AnimationHost
/// (InitParams::mutator_host), settings, the actual executor mode and the
/// embedder background color (WebLayerTreeView forwards it to
/// LayerTreeHost::set_background_color).
pub struct MainHostInit {
    pub id: u64,
    pub owner: super::property_tree_services::PropertyTreesOwnerId,
    pub mutator: super::animation_host::AnimationHostOwner,
    pub settings: super::layer_tree_settings::LayerTreeSettings,
    pub threaded: bool,
    pub background_color: Option<compositor_values::color4f::Color4f>,
    /// The impl half runs on the same sequence as this host (in-process
    /// Proxy transport): protected-sequence waits
    /// return immediately, as for CompositorMode::SINGLE_THREADED.
    pub impl_on_owner_sequence: bool,
    /// LayerTreeHost::proxy_ (layer_tree_host.h:1087): the ProxyMain state the
    /// host posts its requests to (the sequence the main half runs on, the
    /// posted Proxy effects and the main task runner). No Host, Layer or Page
    /// reference can be recovered from it; it is read from the impl thread
    /// inside the protected sequence.
    pub sink: std::sync::Arc<dyn crate::runtime::layer_tree_host_proxy::ProxyMainSink>,
}
