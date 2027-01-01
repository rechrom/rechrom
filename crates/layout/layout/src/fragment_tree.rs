//! LayoutView::GetPhysicalFragment(0) (core/layout/layout_view.cc).
//! Keep the native pass scope alive until the end of the walk. Only the
//! paint lifecycle can borrow the write-capable publication for a call.
#![allow(non_snake_case)]
use crate::lifecycle::ILayoutEngine;
use crate::result::{FragmentWalk, LayoutPaintOutput, PaintFragmentCursor, PaintFragmentView};
use crate::LayoutEngine;

use crate::result::{FragmentFacts, FragmentId};
use layout_base::layout_engine::FragmentQueries;

pub struct FragmentTree<'a> {
    input: LayoutPaintOutput<'a>,
    queries: Option<FragmentQueries<'a>>,
}

impl LayoutEngine {
    pub fn Fragments(&self) -> Option<FragmentTree<'_>> {
        LayoutPaintOutput::from_engine(&self.engine).map(FragmentTree::new)
    }
}

impl<'a> FragmentTree<'a> {
    pub fn new(output: LayoutPaintOutput<'a>) -> Self {
        Self {
            queries: FragmentQueries::new(&output),
            input: output,
        }
    }

    #[inline]
    pub fn Query<'q>(&'q self, id: FragmentId<'q>) -> Option<FragmentFacts<'q>> {
        self.queries.as_ref()?.Query(id)
    }

    /// A layout may have physical fragments before Paint commits its input.
    pub fn Root(&self) -> Option<PaintFragmentView<'_>> {
        PaintFragmentCursor::TryFromHandle(self.input.Handle()).map(PaintFragmentCursor::AsView)
    }

    #[inline]
    pub fn Ids(&self) -> Option<impl Iterator<Item = FragmentId<'_>>> {
        Some(self.Iter()?.map(PaintFragmentView::Id))
    }

    pub fn Iter(&self) -> Option<FragmentWalk<'_>> {
        Some(self.Root()?.Iter())
    }
}

/// A writer needs an engine borrow. A FragmentTree or a view by itself
/// cannot open a paint transaction or recover a cursor or lease.
pub trait PaintInputScope: ILayoutEngine {
    /// Write one identified occurrence. The iterator need not be alive.
    /// A stale or foreign ID declines the edit without invoking it.
    ///
    /// # Safety
    /// Only the lifecycle writer may edit, with no active payload aliases.
    unsafe fn WriteFragmentPaintData<T>(
        &self,
        id: FragmentId<'_>,
        edit: impl FnOnce(&mut crate::result::FragmentPaintData) -> T,
    ) -> Option<T> {
        let tree = self.Fragments()?;
        unsafe { tree.input.WriteFragmentPaintData(id, edit) }
    }

    fn WithPaintInput<T>(&self, paint: impl FnOnce(&LayoutPaintOutput<'_>) -> T) -> Option<T> {
        let tree = self.Fragments()?;
        Some(paint(&tree.input))
    }
}

impl<E: ILayoutEngine + ?Sized> PaintInputScope for E {}

/// The local root paints its prepared child frames together. Keep their
/// pass scopes open in frame order without copying fragment storage.
pub fn WithChildPaintInputs<'a, T>(
    children: impl Iterator<Item = &'a dyn ILayoutEngine>,
    paint: impl FnOnce(&[LayoutPaintOutput<'_>]) -> T,
) -> Option<T> {
    let inputs = children
        .map(|child| child.Fragments().map(|tree| tree.input))
        .collect::<Option<Vec<_>>>()?;
    Some(paint(&inputs))
}

/// Adapter for operations that still need native layer/fragment relationships.
/// The native root stays local to the read, including nested frame reads.
pub fn WithNativeFragments<T>(
    engine: &dyn ILayoutEngine,
    read: impl FnOnce(PaintFragmentCursor<'_>) -> T,
) -> Option<T> {
    let tree = engine.Fragments()?;
    Some(read(PaintFragmentCursor::TryFromHandle(
        tree.input.Handle(),
    )?))
}
