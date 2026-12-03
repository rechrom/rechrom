//! Layout cache values, the reuse decisions over plain values, and the
//! `layout_reuse.` trace (formerly the `layout_reuse` crate). The lookups
//! over LayoutBox and ConstraintSpace live beside their Blink classes
//! (`layout_reuse_package`, `internal::layout_utils`) and record here.

pub mod block_formatting_context;
pub mod cache_decision;
pub mod layout_cache_status;
pub mod layout_tree_update_stats;
pub mod min_max_sizes;
pub mod min_max_sizes_cache;
pub mod recent_entries;
pub mod trace;

pub use block_formatting_context::{
    calculate_block_formatting_context_reuse, BlockFormattingContextReuseAdjustment,
    BlockFormattingContextReuseInput, BlockFormattingContextReuseReason,
};
pub use cache_decision::LayoutCacheDecisionReason;
pub use layout_cache_status::LayoutCacheStatus;
pub use layout_tree_update_stats::LayoutTreeUpdateStats;
pub use min_max_sizes::{MinMaxSizes, MinMaxSizesResult};
pub use min_max_sizes_cache::MinMaxSizesCache;
pub use recent_entries::RecentEntries;
pub use trace::{
    retain_tree_span, LayoutReuseLookupTrace, LayoutReuseTraceSession, LayoutReuseTraceStats,
};
