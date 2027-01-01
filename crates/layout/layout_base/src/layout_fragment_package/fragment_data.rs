use memory_allocator::MemoryAllocator;
use std::cell::{Cell, OnceCell, RefCell, UnsafeCell};
use std::ops::{Deref, DerefMut};
use std::rc::Rc;

use crate::internal::paint_layer::PaintLayer;

use foundation::{
    HeapVector, MakeGarbageCollected, Member, NewUniqueObjectId, PhysicalOffset, UniqueObjectId,
    Visitor,
};
use layout_geometry::geometry::axis::{
    kPhysicalAxesHorizontal, kPhysicalAxesVertical, PhysicalAxes,
};

use crate::internal::sticky_position_scrolling_constraints::{
    PerAxisData, StickyConstraintsData, StickyPositionScrollingConstraints,
};

// C++ nests RareData under FragmentData. Rust keeps it beside the owner so
// the list and GC tracing code can address it without inheritance.
// cpp: core/paint/fragment_data.h:205-235
pub(crate) struct FragmentDataRareData {
    pub(crate) additional_fragments: HeapVector<Member<FragmentData>>,
    pub(crate) unique_id: UniqueObjectId,
    // These object-wide values are stored only on the first fragment.
    // cpp: core/paint/fragment_data.h:218-226
    pub(crate) layer: Member<PaintLayer>,
    pub(crate) x_sticky_constraints: Member<PerAxisData>,
    pub(crate) y_sticky_constraints: Member<PerAxisData>,
}

impl Default for FragmentDataRareData {
    // cpp: core/paint/fragment_data.cc:16-17
    fn default() -> Self {
        Self {
            additional_fragments: HeapVector::default(),
            unique_id: 0,
            layer: Member::default(),
            x_sticky_constraints: Member::default(),
            y_sticky_constraints: Member::default(),
        }
    }
}

#[allow(non_snake_case)]
impl FragmentDataRareData {
    // cpp: core/paint/fragment_data.h:213
    // cpp: core/paint/fragment_data.cc:19-23
    pub(crate) fn EnsureId(&mut self) {
        if self.unique_id == 0 {
            self.unique_id = NewUniqueObjectId();
        }
    }

    // cpp: core/paint/fragment_data.h:216
    // cpp: core/paint/fragment_data.cc:34-41
    pub(crate) fn Trace(&self, visitor: &mut Visitor) {
        visitor.Trace(&self.layer);
        visitor.Trace(&self.x_sticky_constraints);
        visitor.Trace(&self.y_sticky_constraints);
        visitor.Trace(&self.additional_fragments);
    }
}

/// Process-unique publication and resource serials. The bound owner is
/// FragmentPaintData::resident_owner, shared by binding checks and painters.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct FragmentPaintBinding {
    pub publication: u64,
    pub resource_epoch: u64,
    /// Whether the binding knew the occurrence's display-item fragment scope.
    pub scope_known: bool,
}

/// Rust-only Paint sidecar of one fragment occurrence, attached to the
/// FragmentData Chromium keeps that occurrence's paint state on
/// (core/paint/fragment_data.h; PhysicalBoxFragment::GetFragmentData(),
/// physical_box_fragment.cc). Chromium stores PaintOffset and
/// ObjectPaintProperties on FragmentData itself; Rechrom's PrePaint/Paint
/// boundary keeps its derived per-fragment values (FragmentPaintData)
/// beside them. The value is reference counted only so a LayoutResultHandle
/// lease can keep the sidecar of a FragmentData removed by
/// FragmentDataList::Shrink alive while PrePaint still borrows it; its
/// ordinary lifetime is the FragmentData's, i.e. the LayoutObject's.
pub struct FragmentPaintSidecar {
    data: UnsafeCell<crate::fragment_tree::FragmentPaintData>,
    binding: Cell<FragmentPaintBinding>,
    // The first occurrence needs only its sidecar. Further occurrences (a
    // wrapped run, another column, or a box and its inline item) are keyed
    // independently. Keys and sidecars stay fixed across rebinding.
    key: u64,
    additional: OnceCell<Box<RefCell<KeyedPaintSidecars>, MemoryAllocator>>,
    // The paint side of Chromium's FragmentData that PrePaint writes
    // (paint_offset_ and RareData's paint_properties,
    // local_border_box_properties, cull rects;
    // core/paint/fragment_data.h:239-240,228-233). Kept beside `data`, not
    // in its shared payload, and untouched by LayoutPaintState::Bind, so it
    // follows this occurrence's FragmentData across relayout and
    // republication as Chromium's FragmentData stays on the LayoutObject.
    pre_paint: crate::boundary_types::PrePaintSlot,
}

#[allow(non_snake_case)]
impl FragmentPaintSidecar {
    pub fn NewIn(owner: &MemoryAllocator) -> FragmentPaintSidecarRef {
        Self::new_for(0, owner)
    }

    fn new_for(key: u64, owner: &MemoryAllocator) -> FragmentPaintSidecarRef {
        Rc::new_in(
            Self {
                data: UnsafeCell::new(Default::default()),
                binding: Cell::new(FragmentPaintBinding::default()),
                key,
                additional: OnceCell::new(),
                pre_paint: crate::boundary_types::PrePaintSlot::new_in(owner.clone()),
            },
            owner.clone(),
        )
    }

    /// The occurrence's PrePaint output slot (PaintFragmentCursor::
    /// PrePaintSlot).
    pub fn PrePaint(&self) -> &crate::boundary_types::PrePaintSlot {
        &self.pre_paint
    }

    /// The canonical sidecar value. Callers uphold the PrePaint/Paint
    /// single-writer discipline of PaintFragmentCursor::WriteFragmentPaintData.
    pub(crate) fn Data(&self) -> *mut crate::fragment_tree::FragmentPaintData {
        self.data.get()
    }

    pub(crate) fn ResidentOwner(&self) -> crate::boundary_types::ResidentFragmentOwner {
        // Read only the owner. The publication sequence is the sole writer.
        unsafe { (*self.data.get()).resident_owner }
    }

    pub fn Binding(&self) -> FragmentPaintBinding {
        self.binding.get()
    }

    pub fn SetBinding(&self, binding: FragmentPaintBinding) {
        self.binding.set(binding);
    }
}

pub type FragmentPaintSidecarRef = Rc<FragmentPaintSidecar, MemoryAllocator>;
pub(crate) type KeyedPaintSidecars = std::collections::HashMap<
    u64,
    FragmentPaintSidecarRef,
    foundation::TrustedIdentityBuildHasher,
    MemoryAllocator,
>;

// cpp: core/paint/fragment_data.h:28-30,239-244
pub struct FragmentData {
    pub(crate) paint_offset_: PhysicalOffset,
    pub(crate) rare_data_: Member<FragmentDataRareData>,
    // Empty in geometry-only layouts. The Rc points at stable storage even
    // when the fragment list shrinks while an older result holds a lease.
    paint_sidecar_: OnceCell<FragmentPaintSidecarRef>,
    #[cfg(debug_assertions)]
    is_first_: bool,
}

impl Default for FragmentData {
    fn default() -> Self {
        Self {
            paint_offset_: PhysicalOffset::default(),
            rare_data_: Member::default(),
            paint_sidecar_: OnceCell::new(),
            #[cfg(debug_assertions)]
            is_first_: false,
        }
    }
}

#[allow(non_snake_case)]
impl FragmentData {
    // cpp: core/paint/fragment_data.h:48-52
    pub fn Layer(&self) -> *mut PaintLayer {
        self.AssertIsFirst();
        let rare = self.rare_data_.Get();
        if rare.is_null() {
            std::ptr::null_mut()
        } else {
            unsafe { &*rare }.layer.Get()
        }
    }

    // cpp: core/paint/fragment_data.cc:25-32,49-53
    pub fn SetLayer(&mut self, layer: *mut PaintLayer) {
        self.AssertIsFirst();
        if self.rare_data_.Get().is_null() && layer.is_null() {
            return;
        }
        let rare = self.EnsureRareData();
        let previous = rare.layer.Get();
        if !previous.is_null() && previous != layer {
            unsafe { &mut *previous }.Destroy();
            rare.x_sticky_constraints = Member::default();
            rare.y_sticky_constraints = Member::default();
        }
        rare.layer = Member::from_ptr(layer);
    }

    // cpp: core/paint/fragment_data.h:57-64
    pub fn StickyConstraints(&self) -> StickyPositionScrollingConstraints {
        self.AssertIsFirst();
        let rare = self.rare_data_.Get();
        if rare.is_null() {
            return StickyPositionScrollingConstraints::default();
        }
        let rare = unsafe { &*rare };
        StickyPositionScrollingConstraints::new(
            rare.x_sticky_constraints.Get(),
            rare.y_sticky_constraints.Get(),
        )
    }

    // cpp: core/paint/fragment_data.h:66-70
    pub fn HasStickyConstraints(&self) -> bool {
        self.AssertIsFirst();
        let rare = self.rare_data_.Get();
        !rare.is_null()
            && (!unsafe { &*rare }.x_sticky_constraints.Get().is_null()
                || !unsafe { &*rare }.y_sticky_constraints.Get().is_null())
    }

    // cpp: core/paint/fragment_data.h:72-88
    pub fn SetStickyConstraints(&mut self, constraints: StickyConstraintsData) -> bool {
        self.AssertIsFirst();
        debug_assert!(!constraints.x_data.is_null() || !constraints.y_data.is_null());
        let rare = self.EnsureRareData();
        let mut changed = false;
        if !constraints.x_data.is_null() {
            changed = true;
            rare.x_sticky_constraints = Member::from_ptr(constraints.x_data);
        }
        if !constraints.y_data.is_null() {
            changed = true;
            rare.y_sticky_constraints = Member::from_ptr(constraints.y_data);
        }
        changed
    }

    // cpp: core/paint/fragment_data.h:90-108
    pub fn ClearStickyConstraints(&mut self, axes_to_clear: PhysicalAxes) -> bool {
        self.AssertIsFirst();
        let rare = self.rare_data_.Get();
        if rare.is_null() {
            return false;
        }
        let rare = unsafe { &mut *rare };
        let mut changed = false;
        if (axes_to_clear & kPhysicalAxesHorizontal).is_nonzero()
            && !rare.x_sticky_constraints.Get().is_null()
        {
            rare.x_sticky_constraints = Member::default();
            changed = true;
        }
        if (axes_to_clear & kPhysicalAxesVertical).is_nonzero()
            && !rare.y_sticky_constraints.Get().is_null()
        {
            rare.y_sticky_constraints = Member::default();
            changed = true;
        }
        changed
    }

    // cpp: core/paint/fragment_data.h:32-35
    pub fn PaintOffset(&self) -> PhysicalOffset {
        self.paint_offset_
    }

    // cpp: core/paint/fragment_data.h:36-38
    pub fn SetPaintOffset(&mut self, paint_offset: &PhysicalOffset) {
        self.paint_offset_ = *paint_offset;
    }

    // cpp: core/paint/fragment_data.h:40-44
    pub fn UniqueId(&self) -> UniqueObjectId {
        let rare = self.rare_data_.Get();
        debug_assert!(!rare.is_null());
        unsafe { &*rare }.unique_id
    }

    // cpp: core/paint/fragment_data.h:123
    pub fn EnsureId(&mut self) {
        self.EnsureRareData().EnsureId();
    }

    // cpp: core/paint/fragment_data.h:124
    pub fn HasUniqueId(&self) -> bool {
        let rare = self.rare_data_.Get();
        !rare.is_null() && unsafe { &*rare }.unique_id != 0
    }

    // Additional physical fragments each have just their own sidecar.
    pub(crate) fn OwnPaintSidecar(&self, owner: &MemoryAllocator) -> &FragmentPaintSidecarRef {
        self.paint_sidecar_
            .get_or_init(|| FragmentPaintSidecar::NewIn(owner))
    }

    // C++ has a default destructor; Rust field ownership supplies it.
    // cpp: core/paint/fragment_data.h:191

    // cpp: core/paint/fragment_data.h:192
    pub fn Trace(&self, visitor: &mut Visitor) {
        visitor.Trace(&self.rare_data_);
    }

    // cpp: core/paint/fragment_data.h:199-203
    pub(crate) fn AssertIsFirst(&self) {
        #[cfg(debug_assertions)]
        debug_assert!(self.is_first_);
    }

    // cpp: core/paint/fragment_data.h:237
    // cpp: core/paint/fragment_data.cc:43-47
    pub(crate) fn EnsureRareData(&mut self) -> &mut FragmentDataRareData {
        if self.rare_data_.Get().is_null() {
            self.rare_data_ =
                Member::from_ptr(MakeGarbageCollected(FragmentDataRareData::default()));
        }
        unsafe { &mut *self.rare_data_.Get() }
    }
}

// FragmentDataList stores its first item inline, as the C++ derived object
// does, while additional entries remain GC-owned through RareData.
// cpp: core/paint/fragment_data.h:247-254
#[repr(C)]
pub struct FragmentDataList {
    base_: FragmentData,
    // Synchronization is per object, independent of how many fragments
    // have paint data. Only the first entry survives every Shrink.
    sync_publication_: Cell<u64>,
}

impl Default for FragmentDataList {
    fn default() -> Self {
        Self {
            base_: FragmentData {
                #[cfg(debug_assertions)]
                is_first_: true,
                ..FragmentData::default()
            },
            sync_publication_: Cell::new(0),
        }
    }
}

impl Deref for FragmentDataList {
    type Target = FragmentData;

    fn deref(&self) -> &Self::Target {
        &self.base_
    }
}

impl DerefMut for FragmentDataList {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.base_
    }
}

#[allow(non_snake_case)]
impl FragmentDataList {
    pub(crate) fn FragmentListSyncPublication(&self) -> u64 {
        self.sync_publication_.get()
    }

    pub(crate) fn SetFragmentListSyncPublication(&self, publication: u64) {
        self.sync_publication_.set(publication);
    }

    /// Key zero denotes the first physical fragment. InlineItemInstanceId
    /// and FragmentainerInstanceId always produce nonzero keys. Either kind
    /// may be the first one encountered by a walk.
    pub(crate) fn PaintSidecar(
        &self,
        key: u64,
        owner: &MemoryAllocator,
    ) -> *const FragmentPaintSidecar {
        let first = self
            .base_
            .paint_sidecar_
            .get_or_init(|| FragmentPaintSidecar::new_for(key, owner));
        if first.key == key {
            return Rc::as_ptr(first);
        }
        let others = first.additional.get_or_init(|| {
            let table = KeyedPaintSidecars::with_hasher_in(Default::default(), owner.clone());
            Box::new_in(RefCell::new(table), owner.clone())
        });
        // Only the Rc handles can move on insertion. No occurrence is
        // removed while the result retains the first FragmentData.
        Rc::as_ptr(
            others
                .borrow_mut()
                .entry(key)
                .or_insert_with(|| FragmentPaintSidecar::new_for(key, owner)),
        )
    }

    pub(crate) fn VisitPaintSidecars(&self, visit: &mut dyn FnMut(&FragmentPaintSidecar)) {
        for index in 0..self.size() {
            if let Some(sidecar) = self.at(index).paint_sidecar_.get() {
                visit(sidecar);
            }
        }
        if let Some(others) = self
            .base_
            .paint_sidecar_
            .get()
            .and_then(|first| first.additional.get())
        {
            for sidecar in others.borrow().values() {
                visit(sidecar);
            }
        }
    }

    // cpp: core/paint/fragment_data.h:256
    // cpp: core/paint/fragment_data.cc:164-169
    pub fn AppendNewFragment(&mut self) -> &mut FragmentData {
        self.AssertIsFirst();
        // The first PrePaint cursor can grow the fragment list outside layout.
        let mut heap = foundation::LayoutHeapScope::new();
        heap.DeferCollection();
        let fragment = MakeGarbageCollected(FragmentData::default());
        self.EnsureRareData()
            .additional_fragments
            .push(Member::from_ptr(fragment));
        unsafe { &mut *fragment }
    }

    // cpp: core/paint/fragment_data.h:257
    // cpp: core/paint/fragment_data.cc:171-177
    pub fn Shrink(&mut self, new_size: u32) {
        if new_size < 1 || new_size > self.size() {
            std::process::abort();
        }
        let rare = self.rare_data_.Get();
        if !rare.is_null() {
            unsafe { &mut *rare }
                .additional_fragments
                .truncate((new_size - 1) as usize);
        }
    }

    // cpp: core/paint/fragment_data.h:259-262
    pub fn front_mut(&mut self) -> &mut FragmentData {
        self.AssertIsFirst();
        &mut self.base_
    }

    // cpp: core/paint/fragment_data.h:263-266
    pub fn front(&self) -> &FragmentData {
        self.AssertIsFirst();
        &self.base_
    }

    // cpp: core/paint/fragment_data.h:267
    // cpp: core/paint/fragment_data.cc:179-185
    pub fn back_mut(&mut self) -> &mut FragmentData {
        self.AssertIsFirst();
        let rare = self.rare_data_.Get();
        if !rare.is_null() {
            if let Some(last) = unsafe { &*rare }.additional_fragments.last() {
                return unsafe { &mut *last.Get() };
            }
        }
        &mut self.base_
    }

    // cpp: core/paint/fragment_data.h:268
    // cpp: core/paint/fragment_data.cc:187-189
    pub fn back(&self) -> &FragmentData {
        self.AssertIsFirst();
        let rare = self.rare_data_.Get();
        if !rare.is_null() {
            if let Some(last) = unsafe { &*rare }.additional_fragments.last() {
                return unsafe { &*last.Get() };
            }
        }
        &self.base_
    }

    // cpp: core/paint/fragment_data.h:269
    // cpp: core/paint/fragment_data.cc:191-198
    pub fn at_mut(&mut self, idx: u32) -> &mut FragmentData {
        self.AssertIsFirst();
        if idx == 0 {
            return &mut self.base_;
        }
        let rare = self.rare_data_.Get();
        if rare.is_null() {
            std::process::abort();
        }
        let member = unsafe { &*rare }
            .additional_fragments
            .get((idx - 1) as usize)
            .unwrap_or_else(|| std::process::abort());
        unsafe { &mut *member.Get() }
    }

    // cpp: core/paint/fragment_data.h:270
    // cpp: core/paint/fragment_data.cc:200-202
    pub fn at(&self, idx: u32) -> &FragmentData {
        self.AssertIsFirst();
        if idx == 0 {
            return &self.base_;
        }
        let rare = self.rare_data_.Get();
        if rare.is_null() {
            std::process::abort();
        }
        let member = unsafe { &*rare }
            .additional_fragments
            .get((idx - 1) as usize)
            .unwrap_or_else(|| std::process::abort());
        unsafe { &*member.Get() }
    }

    // cpp: core/paint/fragment_data.h:271
    // cpp: core/paint/fragment_data.cc:204-206
    pub fn size(&self) -> u32 {
        let rare = self.rare_data_.Get();
        if rare.is_null() {
            1
        } else {
            unsafe { &*rare }.additional_fragments.len() as u32 + 1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use foundation::{LayoutUnit, PhysicalRect};
    use layout_geometry::geometry::axis::{
        kPhysicalAxesHorizontal, kPhysicalAxesVertical, PhysicalAxis,
    };

    fn axis_data(axis: PhysicalAxis) -> *mut PerAxisData {
        MakeGarbageCollected(PerAxisData::new(
            axis,
            &PhysicalRect::default(),
            &PhysicalRect::default(),
            &PhysicalRect::default(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            false,
            Some(LayoutUnit::default()),
            None,
            None,
            None,
        ))
    }

    #[test]
    fn first_paint_occurrence_needs_no_map_and_survives_later_insertions() {
        let owner = MemoryAllocator::new("FragmentPaint");
        for (first, second) in [(0, 7), (7, 0)] {
            let list = FragmentDataList::default();
            assert!(list.paint_sidecar_.get().is_none());
            let slot = list.PaintSidecar(first, &owner);
            assert_eq!(slot, list.PaintSidecar(first, &owner));
            assert!(list.paint_sidecar_.get().unwrap().additional.get().is_none());

            let other = list.PaintSidecar(second, &owner);
            assert_ne!(slot, other);
            for key in 8..64 {
                list.PaintSidecar(key, &owner);
            }
            assert_eq!(slot, list.PaintSidecar(first, &owner));
            assert_eq!(other, list.PaintSidecar(second, &owner));
            let mut count = 0;
            list.VisitPaintSidecars(&mut |_| count += 1);
            assert_eq!(count, 58);
        }
        assert_eq!(owner.stats().unwrap().live_bytes, 0);
    }

    #[test]
    fn sticky_constraints_live_on_the_first_fragment_and_clear_per_axis() {
        let mut heap = foundation::LayoutHeapScope::new();
        heap.DeferCollection();
        let mut list = FragmentDataList::default();
        let x_data = axis_data(PhysicalAxis::kHorizontal);
        let y_data = axis_data(PhysicalAxis::kVertical);

        assert!(list.SetStickyConstraints(StickyConstraintsData { x_data, y_data }));
        assert!(list.HasStickyConstraints());
        assert_eq!(
            list.StickyConstraints().AxisData(PhysicalAxis::kHorizontal),
            x_data
        );
        assert_eq!(
            list.StickyConstraints().AxisData(PhysicalAxis::kVertical),
            y_data
        );

        assert!(list.ClearStickyConstraints(kPhysicalAxesHorizontal));
        assert!(list
            .StickyConstraints()
            .AxisData(PhysicalAxis::kHorizontal)
            .is_null());
        assert!(!list
            .StickyConstraints()
            .AxisData(PhysicalAxis::kVertical)
            .is_null());
        assert!(list.ClearStickyConstraints(kPhysicalAxesVertical));
        assert!(!list.HasStickyConstraints());
    }
}
