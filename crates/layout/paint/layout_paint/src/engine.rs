use crate::{LayoutPublicationEngine, RetainedPaintEngine, ScrollPaintPropertyEngine};
use layout_base::fragment_tree::{LayoutResultHandle, PaintResources};
use layout_base::internal::layout_input::PaintImage;
use layout_base::internal::layout_object::LayoutObject;
use layout_base::internal::layout_object_builder::{
    LayoutObjectTree, PaintInputUpdate, PaintResourceFacts,
};
use layout_base::internal::layout_object_factory_set::LayoutObjectFactorySet;
use layout_base::internal::layout_pass_scope::LayoutObjectFactoryScope;
use layout_base::layout_engine::{
    ILayoutPaintEngine, ILayoutPublicationEngine, IRetainedPaintEngine, IScrollPaintPropertyEngine,
    LayoutPaintPass, PaintFragmentCursor, PrePaintInputUpdate, ScrollLayoutResult,
};
use layout_base::style_projection::StyleResourceBindings;
use layout_style::style::computed_style::ComputedStyle as StyleComputedStyle;

pub struct LayoutPaintEngine {
    publication: Box<dyn ILayoutPublicationEngine>,
    retained: Box<dyn IRetainedPaintEngine>,
    pub(crate) scroll: Box<dyn IScrollPaintPropertyEngine>,
}

impl LayoutPaintEngine {
    pub fn new(
        publication: Box<dyn ILayoutPublicationEngine>,
        retained: Box<dyn IRetainedPaintEngine>,
        scroll: Box<dyn IScrollPaintPropertyEngine>,
    ) -> Self {
        Self {
            publication,
            retained,
            scroll,
        }
    }
}

impl Default for LayoutPaintEngine {
    fn default() -> Self {
        Self::new(
            Box::new(LayoutPublicationEngine),
            Box::new(RetainedPaintEngine),
            Box::new(ScrollPaintPropertyEngine),
        )
    }
}

impl ILayoutPaintEngine for LayoutPaintEngine {
    fn Update(&self, pass: LayoutPaintPass<'_>, update: PrePaintInputUpdate) -> bool {
        match update {
            PrePaintInputUpdate::Document => pass.PublishDocument(self.publication.as_ref()),
            PrePaintInputUpdate::PendingNodes => pass.RefreshPending(self.retained.as_ref()),
            PrePaintInputUpdate::AnimatedNodes => pass.RefreshAnimated(),
        }
    }

    fn UpdateScroll(
        &self,
        pass: LayoutPaintPass<'_>,
        offset_only: bool,
        refresh_cull_rect: bool,
    ) -> ScrollLayoutResult {
        pass.UpdateScroll(
            self.publication.as_ref(),
            offset_only,
            refresh_cull_rect,
            |update, mode| self.RefreshScroll(update, mode),
        )
    }

    fn UpdateStyle(
        &self,
        tree: &mut LayoutObjectTree,
        node_id: u64,
        style: &StyleComputedStyle,
        resources: &StyleResourceBindings<'_>,
    ) -> Option<PaintInputUpdate> {
        self.retained.UpdateStyle(tree, node_id, style, resources)
    }

    fn UpdateAnimatedStyle(
        &self,
        fragments: &LayoutResultHandle,
        objects: &LayoutObjectFactorySet,
        node_id: u64,
        style: &StyleComputedStyle,
    ) -> Option<f32> {
        // Physical fragments retain their source objects. Keep the document’s
        // factory table in scope for the whole visit.
        let _scope = LayoutObjectFactoryScope::new(objects);
        self.retained.UpdateAnimatedStyle(fragments, node_id, style)
    }

    fn UpdateSelection(
        &self,
        fragments: &LayoutResultHandle,
        objects: &mut dyn Iterator<Item = &LayoutObject>,
    ) {
        let root = PaintFragmentCursor::FromHandle(fragments);
        let mut seen_objects = std::collections::HashSet::new();
        let mut seen_fragments = std::collections::HashSet::new();
        for object in objects {
            let mut current = std::ptr::from_ref(object);
            while let Some(object) = unsafe { current.as_ref() } {
                if !seen_objects.insert(current) {
                    break;
                }
                root.VisitSelectionInputsForObject(object, &mut |cursor| {
                    if cursor.PaintDataOption().is_none()
                        || !seen_fragments.insert(cursor.FragmentInstanceId())
                    {
                        return;
                    }
                    unsafe { cursor.RefreshSelectionInvalidation() };
                });
                current = object.Parent();
            }
        }
    }

    fn UpdateResources(
        &self,
        fragments: &LayoutResultHandle,
        update: &mut dyn FnMut(&mut PaintResources),
    ) {
        fragments.UpdateDocumentResources(update);
    }

    fn InvalidateDocumentImages(
        &self,
        tree: &mut LayoutObjectTree,
        images: &[PaintImage],
    ) -> usize {
        tree.InvalidateDocumentImageClients(images)
    }

    fn InvalidateResources(
        &self,
        tree: &mut LayoutObjectTree,
        before: &PaintResourceFacts<'_>,
        after: &PaintResourceFacts<'_>,
    ) -> usize {
        tree.InvalidatePaintResourceClients(before, after)
    }
}
