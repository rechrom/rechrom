// The fragment tree (Chromium `core/layout` fragment classes): break tokens,
// builders, PhysicalFragment/PhysicalBoxFragment, FragmentItem(s),
// InlineCursor, LayoutResult and the fragment Paint sidecars. Fragments are
// base: the sources live in `fragment/` and these modules
// mount them at the crate root paths (`crate::physical_box_fragment`, ...)
// that base and the algorithm crates name. The module keeps its historical
// `layout_fragment_package` name so profiler symbols stay comparable.
//
// `api`, `internal_headers`, and `runtime` are Bazel targets of one package.
// This module keeps their modules together; callers should use only
// interfaces allowed by the original target visibility.
pub mod block_break_token;
pub mod box_fragment_builder;
pub mod break_token;
pub mod algorithm_data;
pub mod break_token_algorithm_data;
pub mod fragment_builder;
pub mod fragment_data;
pub mod fragment_data_iterator;
pub mod fragment_item;
pub mod fragment_items;
pub mod fragment_items_builder;
pub mod fragment_tree;
pub mod inline_break_token;
pub mod inline_cursor;
pub mod inline_items_data;
pub mod layout_result;
pub mod logical_box_fragment;
pub mod logical_fragment;
pub mod logical_fragment_link;
pub mod logical_line_container;
pub mod logical_line_item;
pub mod physical_fragment;
pub mod physical_fragment_data;
pub mod physical_fragment_link;
pub mod physical_fragment_rare_data;
pub mod physical_line_box_fragment;
mod trace_bindings;

pub mod physical_box_fragment;
mod hit_test_geometry;
