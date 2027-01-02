//! Query observes document facts. GetUpdate borrows outstanding work without
//! draining it, so a rejected update can still fall back to a full attachment.
use crate::persistent_document::PersistentDocument;
use crate::style_state::{
    ICounterStyleResolver, StyleChanges, StyleDirtyTraverser, StyleUpdateImpact,
};

#[derive(Clone, Copy)]
pub struct DocumentQuery<'a>(&'a PersistentDocument);
#[derive(Clone, Copy)]
pub struct DocumentUpdate<'a>(&'a PersistentDocument);

impl PersistentDocument {
    #[inline]
    pub fn Query(&self) -> DocumentQuery<'_> {
        DocumentQuery(self)
    }

    #[inline]
    pub fn GetUpdate(&self) -> DocumentUpdate<'_> {
        DocumentUpdate(self)
    }

    pub(crate) fn StyleDirtyTraverser(&self) -> StyleDirtyTraverser<'_> {
        self.style_inputs.DirtyTraverser(self)
    }

    pub(crate) fn AcknowledgeStyleChanges(&mut self, revision: StyleChanges) {
        let current = self.StyleDirtyTraverser().Revision();
        self.style_inputs.Acknowledge(current, revision);
    }

    pub(crate) fn PublishCounterStyles(
        &mut self,
        counters: Option<std::rc::Rc<dyn ICounterStyleResolver>>,
    ) {
        self.counter_styles = counters;
    }

    pub(crate) fn RecordStyleImpact(&mut self, impact: StyleUpdateImpact) {
        if impact.layout {
            let revision = &mut self.layout_updates.measurement_geometry_revision;
            *revision = revision.wrapping_add(1);
        }
        self.paint_updates.impact.Merge(impact);
    }

    pub(crate) fn RequireStyleReattachment(&mut self, index: usize) {
        self.layout_updates
            .layout_reattach_nodes
            .insert(self.Node(index).Id());
    }

    pub(crate) fn InvalidateFontMetrics(&mut self) {
        self.style_inputs.fonts_need_update.set(true);
        self.InvalidateStylesForFontMetrics();
        self.InvalidateLayoutGeometry();
    }

    pub(crate) fn InvalidateLayoutGeometry(&mut self) {
        self.paint_updates.impact.Merge(StyleUpdateImpact::LAYOUT);
    }

    pub(crate) fn InvalidatePaint(&mut self, nodes: impl IntoIterator<Item = u64>) {
        self.paint_updates.paint_style_nodes.extend(nodes);
        self.paint_updates.impact.Merge(StyleUpdateImpact {
            paint: true,
            ..Default::default()
        });
    }

    pub fn DidApplyEditingInputs(&mut self) {
        self.layout_updates.editing_input_nodes.clear();
    }

    /// Only retire inputs accepted by the resident LayoutObjects.
    pub fn DidApplyLocalLayout(&mut self, applied: &[u64]) {
        for id in applied {
            self.layout_updates.layout_style_nodes.remove(id);
            self.layout_updates.geometry_input_nodes.remove(id);
        }
    }

    pub fn DidApplyLayoutTree(&mut self) {
        self.layout_updates.FinishAttachment();
        self.layout_updates.geometry_input_nodes.clear();
    }

    pub fn DidCommitPaint(&mut self) {
        // A paint commit does not validate pending geometry or editing inputs.
        self.layout_updates.FinishAttachment();
        self.paint_updates.impact = Default::default();
        self.paint_updates.paint_style_nodes.clear();
        self.paint_updates.paint_style_requires_export = false;
    }
}

impl<'a> DocumentQuery<'a> {
    pub fn StyleImpact(self) -> StyleUpdateImpact {
        self.0.paint_updates.impact
    }

    pub fn GeometryRevision(self) -> u64 {
        self.0.layout_updates.measurement_geometry_revision
    }

    pub fn HasStyleChanges(self) -> bool {
        self.0.style_inputs.all_dirty || !self.0.style_inputs.changes.is_empty()
    }

    pub fn HasDirtyStyleElements(self) -> bool {
        !self.0.style_inputs.dirty_style_elements.is_empty()
    }

    pub fn IsStyleElementDirty(self, id: u64) -> bool {
        self.0.style_inputs.dirty_style_elements.contains(&id)
    }

    pub fn NeedsStyleSheetParsing(self, id: u64) -> bool {
        !self.0.style_inputs.parsed_style_elements.contains(&id) || self.IsStyleElementDirty(id)
    }

    pub fn FindCounterStyle(
        self,
        scope: Option<&style_values::TreeScope>,
        name: &foundation::AtomicString,
    ) -> Option<foundation::Persistent<layout_style::style::counter_style::CounterStyle>> {
        let styles = self.0.counter_styles.as_ref()?;
        let root = self.0.StyleTreeScopeRoot(scope)?;
        styles.FindCounterStyle(self.0.LiveNodeAt(root), name)
    }
}

impl<'a> DocumentUpdate<'a> {
    pub fn NeedsLayoutTreeUpdate(self) -> bool {
        self.HasPendingAttachment()
            || !self.0.layout_updates.editing_input_nodes.is_empty()
            || self.0.HasLayoutTreeDetachments()
            || self.0.HasPendingSVGResourceInvalidations()
    }

    pub fn HasPendingAttachment(self) -> bool {
        let layout = &self.0.layout_updates;
        self.RequiresTree()
            || !layout.layout_tree_roots.is_empty()
            || !layout.layout_reattach_nodes.is_empty()
            || !layout.layout_style_nodes.is_empty()
            || !layout.geometry_input_nodes.is_empty()
    }

    pub fn HasGeometryInputs(self) -> bool {
        !self.0.layout_updates.editing_input_nodes.is_empty()
            || !self.0.layout_updates.geometry_input_nodes.is_empty()
    }

    pub fn RequiresTree(self) -> bool {
        self.0.layout_updates.layout_inputs_require_tree
    }

    pub fn RequiresPaintExport(self) -> bool {
        self.0.paint_updates.paint_style_requires_export
    }

    pub fn HasChildReattachments(self) -> bool {
        !self
            .0
            .layout_updates
            .child_needs_reattach_layout_tree
            .is_empty()
    }

    pub fn ChildNeedsReattach(self, id: u64) -> bool {
        self.0
            .layout_updates
            .child_needs_reattach_layout_tree
            .contains(&id)
    }

    pub fn TreeRoots(self) -> impl ExactSizeIterator<Item = u64> + 'a {
        self.0.layout_updates.layout_tree_roots.iter().copied()
    }

    pub fn HasTreeRoot(self, id: u64) -> bool {
        self.0.layout_updates.layout_tree_roots.contains(&id)
    }

    pub fn ReattachNodes(self) -> impl ExactSizeIterator<Item = u64> + 'a {
        self.0.layout_updates.layout_reattach_nodes.iter().copied()
    }

    pub fn NeedsReattach(self, id: u64) -> bool {
        self.0.layout_updates.layout_reattach_nodes.contains(&id)
    }

    pub fn GeometryNodes(self) -> impl ExactSizeIterator<Item = u64> + 'a {
        self.0.layout_updates.geometry_input_nodes.iter().copied()
    }

    pub fn HasGeometry(self, id: u64) -> bool {
        self.0.layout_updates.geometry_input_nodes.contains(&id)
    }

    pub fn EditingNodes(self) -> impl Iterator<Item = u64> + 'a {
        self.0.layout_updates.editing_input_nodes.iter().copied()
    }

    pub fn LayoutStyleNodes(self) -> impl Iterator<Item = u64> + 'a {
        self.0.layout_updates.layout_style_nodes.iter().copied()
    }

    pub fn LayoutStyleCount(self) -> usize {
        self.0.layout_updates.layout_style_nodes.len()
    }

    pub fn HasLayoutStyle(self, id: u64) -> bool {
        self.0.layout_updates.layout_style_nodes.contains(&id)
    }

    pub fn PaintNodes(self) -> impl ExactSizeIterator<Item = u64> + 'a {
        self.0.paint_updates.paint_style_nodes.iter().copied()
    }

    pub fn NeedsPaint(self, id: u64) -> bool {
        self.0.paint_updates.paint_style_nodes.contains(&id)
    }
}
