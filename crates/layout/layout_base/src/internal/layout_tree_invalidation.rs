//! LayoutObject tree invalidation (layout_tree_invalidation.cc): the
//! dirty-bit setters; their walks are in `crate::layout_invalidation`.

mod layout_invalidation_tree;

pub(crate) use layout_invalidation_tree::ShouldInvalidateBeyond;
