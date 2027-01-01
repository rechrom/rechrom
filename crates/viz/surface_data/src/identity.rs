use crate::{
    CoreSurfaceId, EmbedToken, FrameSinkId as CoreFrameSinkId,
    LocalSurfaceId as CoreLocalSurfaceId, SurfaceId, SurfaceRange,
};
use viz_common::surfaces::{
    FrameSinkId as RuntimeFrameSinkId, LocalSurfaceId as RuntimeLocalSurfaceId,
    SurfaceId as RuntimeSurfaceIdValue, SurfaceRange as RuntimeSurfaceRangeValue,
};

impl SurfaceId {
    /// A parent SurfaceDrawQuad uses the same identity as submission.
    pub fn RuntimeId(self) -> RuntimeSurfaceIdValue {
        RuntimeIdFromCore(CoreId(self))
    }

    pub fn RuntimeRange(self) -> RuntimeSurfaceRangeValue {
        RuntimeSurfaceRangeValue {
            start: None,
            end: self.RuntimeId(),
        }
    }
}

pub fn CoreIdFromRuntime(id: &RuntimeSurfaceIdValue) -> CoreSurfaceId {
    CoreSurfaceId::new(
        CoreFrameSinkId::new(id.frame_sink_id.client_id, id.frame_sink_id.sink_id),
        CoreLocalSurfaceId::new(
            id.local_surface_id.parent_sequence_number,
            id.local_surface_id.child_sequence_number,
            EmbedToken::new(
                id.local_surface_id.embed_token[0],
                id.local_surface_id.embed_token[1],
            ),
        ),
    )
}

pub fn CoreRangeFromRuntime(range: &RuntimeSurfaceRangeValue) -> SurfaceRange {
    SurfaceRange::new(
        range.start.as_ref().map(CoreIdFromRuntime),
        CoreIdFromRuntime(&range.end),
    )
}

pub fn RuntimeIdFromCore(id: CoreSurfaceId) -> RuntimeSurfaceIdValue {
    let token = id.local_surface_id().embed_token();
    RuntimeSurfaceIdValue {
        frame_sink_id: RuntimeFrameSinkId {
            client_id: id.frame_sink_id().client_id(),
            sink_id: id.frame_sink_id().sink_id(),
        },
        local_surface_id: RuntimeLocalSurfaceId {
            parent_sequence_number: id.local_surface_id().parent_sequence_number(),
            child_sequence_number: id.local_surface_id().child_sequence_number(),
            embed_token: [token.high, token.low],
        },
    }
}

pub fn CoreId(id: SurfaceId) -> CoreSurfaceId {
    let low = id.0 as u32;
    let high = (id.0 >> 32) as u32;
    CoreSurfaceId::new(
        CoreFrameSinkId::new(high.max(1), low.max(1)),
        CoreLocalSurfaceId::new(1, 1, EmbedToken::new(0x7265_6368_726f_6d00, id.0.max(1))),
    )
}
