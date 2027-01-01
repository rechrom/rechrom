use crate::LayoutPaintEngine;
use foundation::PrepareLayoutHeapForPointerQueries;
use layout_base::layout_commit::fragment_trace::{span, TracePhase};
use layout_base::layout_engine::{ScrollPaintMode, ScrollPaintUpdate};

impl LayoutPaintEngine {
    /// A mixed input with unchanged fragments needs fresh constraints.
    /// A coverage retry can follow an indexed update in the same frame:
    /// without new IDs only the cull baseline needs another visit.
    pub(crate) fn RefreshScroll(
        &self,
        mut update: ScrollPaintUpdate<'_>,
        mode: ScrollPaintMode,
    ) -> bool {
        if mode == ScrollPaintMode::AfterLayout {
            update.WithProperties(|inputs| self.scroll.RefreshAll(inputs, false));
            return false;
        }
        let mut cull =
            (mode == ScrollPaintMode::Cull).then(|| span(TracePhase::RefreshScrollCullData));
        let indexed = update.changed.is_empty()
            || update.WithProperties(|mut inputs| {
                let hit = self.scroll.RefreshIndexed(inputs.Reborrow());
                if mode == ScrollPaintMode::Offset {
                    PrepareLayoutHeapForPointerQueries();
                }
                if !hit {
                    self.scroll.RefreshAll(inputs, true);
                }
                hit
            });
        if let Some(trace) = cull.as_mut() {
            trace.set("indexed_refresh", indexed as u8 as f64);
            let committed = self
                .scroll
                .CommitCullOrigins(update.fragments, update.changed);
            trace.set("committed_origins", committed as f64);
        }
        indexed
    }
}
