use std::sync::Arc;

// cpp: layoutng/internal/custom_layout_payload.h:12-31
pub struct CustomLayoutPayload {
    bytes_: Box<[u8]>,
}

#[allow(non_snake_case)]
impl CustomLayoutPayload {
    // cpp: layoutng/internal/custom_layout_payload.h:18-20
    #[inline(never)]
    pub fn Copy(bytes: &[u8]) -> Arc<Self> {
        Arc::new(Self {
            bytes_: bytes.to_vec().into_boxed_slice(),
        })
    }

    // cpp: layoutng/internal/custom_layout_payload.h:22-22
    pub fn Bytes(&self) -> &[u8] {
        &self.bytes_
    }
}

// cpp: layoutng/internal/custom_layout_payload.h:33-36
pub type SerializedScriptValue = CustomLayoutPayload;

struct CustomLayoutDataResult(foundation::ScopedRefPtr<SerializedScriptValue>);
impl foundation::Traceable for CustomLayoutDataResult {
    fn Trace(&self, _: &mut foundation::Visitor<'_>) {}
}
impl crate::algorithm_data::ILayoutAlgorithmData for CustomLayoutDataResult {
    fn SimplifiedLayoutReuse(&self) -> crate::algorithm_data::SimplifiedLayoutReuse {
        crate::algorithm_data::SimplifiedLayoutReuse::RequireFullLayout
    }

    #[cfg(debug_assertions)]
    fn SimplifiedLayoutIdentity(&self) -> Option<*const ()> {
        Some(self.0.get().cast::<()>())
    }
}
impl crate::box_fragment_builder::BoxFragmentBuilder {
    pub fn SetCustomLayoutData(&mut self, data: foundation::ScopedRefPtr<SerializedScriptValue>) {
        let payload = if data.IsNull() {
            Default::default()
        } else {
            let data = foundation::MakeGarbageCollected(CustomLayoutDataResult(data));
            unsafe { crate::algorithm_data::LayoutAlgorithmData::FromHeap(data) }
        };
        self.SetAlgorithmData(payload);
    }
}
impl crate::layout_result::LayoutResult {
    pub fn CustomLayoutData(&self) -> *mut SerializedScriptValue {
        self.AlgorithmDataAs::<CustomLayoutDataResult>()
            .map_or(std::ptr::null_mut(), |data| data.0.get().cast_mut())
    }
}
