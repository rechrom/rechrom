//! LayoutEngine's per-sequence fragmentainer state. Nested flows get their
//! own cursor. The document engine and the selected child can both be reused.
use crate::{
    block_break_token::BlockBreakToken,
    internal::{
        constraint_space::FragmentationType,
        layout_algorithm::LayoutAlgorithmParams,
        layout_algorithm_set::{BlockAlgorithm, BlockLayoutParams},
    },
    layout_result::{EStatus, LayoutResult},
    physical_box_fragment::PhysicalBoxFragment,
    physical_fragment::BoxType,
};
use foundation::To;

// Blink page_border_box_layout_algorithm.cc:29-52 and
// column_layout_algorithm.cc:935-948,1628-1642. Only positioning needs
// a temporary fragment to populate or extend a page area or column.
enum Content<'a> {
    Flow(&'a BlockAlgorithm),
    Positioned(&'a mut dyn FnMut(BlockLayoutParams<'_>) -> *const LayoutResult),
}

pub struct FragmentainerPass<'a> {
    content: Content<'a>,
    incoming: *const BlockBreakToken,
    candidate: Option<(BoxType, *const BlockBreakToken)>,
}

impl<'a> FragmentainerPass<'a> {
    pub fn new(content: &'a BlockAlgorithm, incoming: *const BlockBreakToken) -> Self {
        Self {
            content: Content::Flow(content),
            incoming,
            candidate: None,
        }
    }

    pub fn Positioned(
        incoming: *const BlockBreakToken,
        layout: &'a mut dyn FnMut(BlockLayoutParams<'_>) -> *const LayoutResult,
    ) -> Self {
        Self {
            content: Content::Positioned(layout),
            incoming,
            candidate: None,
        }
    }

    /// Repeated calls before Advance retry from the same incoming break.
    /// Parents supply their own space, geometry and optional spanner path.
    pub fn Layout(
        &mut self,
        mut params: LayoutAlgorithmParams<'_>,
    ) -> (&LayoutResult, &PhysicalBoxFragment) {
        let expected = match params.space.BlockFragmentationType() {
            FragmentationType::kFragmentPage => BoxType::kPageArea,
            FragmentationType::kFragmentColumn => BoxType::kColumnBox,
            _ => panic!("expected a page or column constraint space"),
        };
        self.candidate = None;
        params.break_token = self.incoming;
        let result = match &mut self.content {
            Content::Flow(child) => child.Layout(&params),
            Content::Positioned(layout) => layout(&params),
        };
        // The child returns a resident result in the current layout heap.
        // Never read a break token from an aborted or unrelated fragment.
        let result = unsafe { result.as_ref() }.expect("missing fragmentainer result");
        assert_eq!(result.Status(), EStatus::kSuccess);
        let physical = result.GetPhysicalFragment();
        assert!(physical.IsBox());
        assert_eq!(physical.GetBoxType(), expected);
        let fragment = unsafe { &*To::<PhysicalBoxFragment>(physical as *const _) };
        self.candidate = Some((expected, fragment.GetBreakToken()));
        (result, fragment)
    }

    /// Accept the last attempt. A null outgoing break ends this flow.
    /// Blink paginated_root_layout_algorithm.cc:55-97 and
    /// column_layout_algorithm.cc:1007-1066. A column can break at a
    /// spanner without consuming any block size.
    #[must_use]
    pub fn Advance(&mut self) -> bool {
        let (kind, next) = self.candidate.take().expect("no fragmentainer to accept");
        if kind == BoxType::kPageArea && !self.incoming.is_null() && !next.is_null() {
            assert!(
                unsafe { (*next).ConsumedBlockSize() > (*self.incoming).ConsumedBlockSize() },
                "page content did not advance"
            );
        }
        self.incoming = next;
        !next.is_null()
    }
}
