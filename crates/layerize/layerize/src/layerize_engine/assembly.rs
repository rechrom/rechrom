//! Selected engines survive reattachment. Each attachment receives fresh
//! resident state. Only the host implementation can create a protected lease
//! over its own allocation.
pub use crate::cc::layers::layer::LayerBorrow;
pub use crate::cc::{
    input::main_thread_scrolling_reason::MainThreadRepaintReasons,
    layers::layer::{LayerContext, LayerRef, MainLayerHostId, MainLayerHostRead},
    trees::{
        effect_node::RenderSurfaceReason, property_tree::ScrollTree, scroll_node::ScrollNode,
        viewport_property_ids::ViewportPropertyIds,
    },
};
pub use crate::commit::main_effects::MainHostInit;
pub use crate::commit::runtime::paint_services::MainLayerServices;
pub use crate::commit::{
    geometry::Rect as LayerUpdateRect, property_tree_services::PropertyTreeFeatures,
    MainPropertyTrees,
};
pub use crate::runtime::main_paint_config::{PaintFeatureValues, SkiaPaintDiagnostics};
pub use crate::runtime::pac_scroll::PacScrollCallbacks;
pub use crate::runtime::paint::{CpuPaintRecord, CpuPaintValueServices, PaintConfigurationError};
pub use crate::runtime::paint::{PaintArtifact, PaintInput};
pub use crate::third_party::blink::renderer::platform::graphics::compositing::{
    paint_artifact_compositor::property_tree::{
        CcEffectNode, CcTransformNode, ClipMask, ClipMaskContext, ClipMaskEngine, ClipMaskLayer,
        ClipNodeData, ClipNodeEngine, ClipSynthesisEngine, ClipSynthesisInput, EffectContributions,
        EffectNodeEngine, IClipMaskEngine, IClipNodeEngine, IClipSynthesisEngine,
        IEffectNodeEngine, IRenderSurfaceReasonEngine, IScrollNodeEngine, ITransformNodeEngine,
        RenderSurfaceReasonEngine, ScrollNodeEngine, SyntheticClip, TransformNodeContext,
        TransformNodeEngine,
    },
    paint_artifact_compositor::{
        ClipPaintPropertyNode, DomNodeId, EffectPaintPropertyNode, ILayerMergeEngine,
        ILayerizationEngine, IPropertyTreeBuilder, IPropertyTreeEngine, LayerListBuilder,
        LayerMergeContext, LayerMergeEngine, LayerNodeIds, LayerizationContext, LayerizationEngine,
        LayerizationResult, PropertyTreeEngine, PropertyTreeInit, PropertyTreeManagerClientFacade,
        PropertyTreeMutation, PropertyTreeState, ScrollPaintPropertyNode,
        TransformPaintPropertyNode, ViewportProperties,
    },
    pending_layer::{LcdTextPreference, MergeResult, PendingLayer},
};
pub use layerize_compositing::artifact::{
    IPaintArtifactCompositor, IPaintArtifactCompositorEngine, PaintArtifactCompositorEngine,
    PaintArtifactCompositorInit, PaintArtifactMutation, PaintArtifactUpdate,
};
pub use layerize_host::{
    CommitPreparationEngine, ICommitPreparationEngine, ILayerUpdateEngine, IMainLayerTreeHost,
    IMainLayerTreeHostEngine, LayerUpdateEngine, MainHostMutation, MainLayerTreeHostEngine,
    MainLayerTreeHostInit,
};
pub use layerize_paint::MainPaintServices;
pub use layerize_paint::{IMainPaintEngine, MainPaintEngine, MainPaintInit};
pub use layerize_paint::{
    IPictureRecordingEngine, IScrollbarCanvas, IScrollbarRasterEngine, PictureRecordingEngine,
    PictureSource, ScrollbarRasterEngine,
};
