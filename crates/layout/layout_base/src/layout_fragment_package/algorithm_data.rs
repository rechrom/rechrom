//! Algorithm-owned data retained by a completed layout result.
//! The handle is the original layout heap edge plus Rust's trait metadata.
//! Copying it never clones a grid tree or allocates a second object.
use foundation::{Member, Traceable, Visitor};
use std::any::Any;

/// What a pass that repositions descendants can do with the old payload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SimplifiedLayoutReuse {
    Retain,
    Discard,
    RequireFullLayout,
}

// Kept: LayoutResult algorithm-specific state, implemented in the owning packages.
pub trait ILayoutAlgorithmData: Traceable + Any {
    fn SimplifiedLayoutReuse(&self) -> SimplifiedLayoutReuse;

    /// Some results depend on an external value whose identity must survive
    /// the cache consistency check even when a new wrapper was allocated.
    #[cfg(debug_assertions)]
    fn SimplifiedLayoutIdentity(&self) -> Option<*const ()> {
        None
    }
}

/// Like a fragment pointer, a handle is valid under the owning layout heap
/// scope or result lease. Only a matching package can interpret the payload.
#[derive(Default, Clone, Copy)]
pub struct LayoutAlgorithmData(Member<dyn ILayoutAlgorithmData>);

impl LayoutAlgorithmData {
    /// # Safety
    /// A non-null pointer must name the start of a live layout heap allocation.
    /// Use the handle only while the owning tree or pass keeps it alive.
    pub unsafe fn FromHeap<T: ILayoutAlgorithmData>(data: *const T) -> Self {
        Self(Member::from_ptr(
            data.cast_mut() as *mut dyn ILayoutAlgorithmData
        ))
    }

    pub fn IsEmpty(&self) -> bool {
        self.0.GetNonNull().is_none()
    }

    fn value(&self) -> Option<&dyn ILayoutAlgorithmData> {
        self.0.GetNonNull().map(|p| unsafe { p.as_ref() })
    }

    /// # Safety
    /// The producer's layout pass or result lease must outlive the borrow.
    /// Call LayoutResult::AlgorithmDataAs for a borrow tied to a result.
    pub unsafe fn Get<T: ILayoutAlgorithmData>(&self) -> Option<&T> {
        (self.value()? as &dyn Any).downcast_ref()
    }

    #[cfg(debug_assertions)]
    pub(super) fn simplified_layout_identity(&self) -> Option<*const ()> {
        self.value()?.SimplifiedLayoutIdentity()
    }

    pub(super) fn SimplifiedLayoutReuse(&self) -> SimplifiedLayoutReuse {
        self.value().map_or(SimplifiedLayoutReuse::Discard, |data| {
            data.SimplifiedLayoutReuse()
        })
    }

    pub(super) fn replace(&mut self, next: Self) {
        if let (Some(old), Some(new)) = (self.value(), next.value()) {
            assert_eq!(
                old.type_id(),
                new.type_id(),
                "one box cannot have two algorithm payloads"
            );
        }
        *self = next;
    }
}

impl Traceable for LayoutAlgorithmData {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        visitor.Trace(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use foundation::{
        CollectLayoutHeapForTesting, LayoutHeapScope, MakeGarbageCollected, Persistent,
        WeakPersistent,
    };

    struct Tracks(u32);
    impl Traceable for Tracks {
        fn Trace(&self, _: &mut Visitor<'_>) {}
    }
    impl ILayoutAlgorithmData for Tracks {
        fn SimplifiedLayoutReuse(&self) -> SimplifiedLayoutReuse {
            SimplifiedLayoutReuse::Retain
        }
    }

    #[test]
    fn retained_payload_is_traced_through_the_handle_and_released_with_its_owner() {
        let weak;
        let root;
        {
            let _scope = LayoutHeapScope::new();
            let ptr = MakeGarbageCollected(Tracks(7));
            weak = WeakPersistent::from_ptr(ptr);
            let mut slot = LayoutAlgorithmData::default();
            assert!(slot.IsEmpty());
            slot.replace(unsafe { LayoutAlgorithmData::FromHeap(ptr) });
            let published = std::mem::take(&mut slot);
            assert!(slot.IsEmpty());
            assert_eq!(
                published.SimplifiedLayoutReuse(),
                SimplifiedLayoutReuse::Retain
            );
            assert!(std::ptr::eq(
                unsafe { published.Get::<Tracks>() }.unwrap(),
                ptr
            ));
            root = Persistent::from_ptr(MakeGarbageCollected(published));
        }
        CollectLayoutHeapForTesting();
        assert!(!weak.Get().is_null());
        assert_eq!(unsafe { (*root.Get()).Get::<Tracks>() }.unwrap().0, 7);
        drop(root);
        CollectLayoutHeapForTesting();
        assert!(weak.Get().is_null());
    }
}
