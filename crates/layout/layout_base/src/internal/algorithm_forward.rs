// These are declarations in the layoutng package, not implementations of the
// algorithm-owned classes. Uninhabited Rust types retain distinct pointer
// identities while preventing this crate from constructing external objects.

// cpp: layoutng/internal/layout_algorithm_set.h:26-31,45-46
pub enum GridLanesSizingSubtreeRequest {}
pub enum GridLanesSubgriddedItemsRequest {}
// The Grid Lanes engine returns a layout_algo_grid::grid_item::GridItems pointer.
pub enum GridItems {}

pub use crate::offset_mapping::OffsetMapping;
pub enum TextDiffRange {}

// cpp: layoutng/internal/inline_item_result.h:31
// Forward declaration of the inline-owned column (`layout_algo_inline`'s
// `inline_item_result_ruby_column`). Inline casts `InlineItemResult::ruby_column`
// to its concrete type; base only tests the member for null.
pub enum InlineItemResultRubyColumn {}

// cpp: layoutng/internal/layout_box.h:50
pub enum CustomLayoutChild {}

// cpp: layoutng/internal/block_node.h:23
pub enum CSSLayoutDefinition {}
