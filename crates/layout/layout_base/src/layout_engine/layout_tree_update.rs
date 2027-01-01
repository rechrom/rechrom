#![allow(non_snake_case)]

use crate::internal::{
    layout_input::NodeKind,
    layout_object::LayoutObject,
    layout_object_builder::LayoutObjectTree,
};
use layout_style::style::computed_style::ComputedStyle as StyleComputedStyle;

/// One `LayoutMutation::TreeUpdate` transaction: the layout-tree operations
/// Blink's DOM calls directly during Document::UpdateStyleAndLayoutTree and
/// Document::Shutdown, under their Blink names (`HasLayoutView`,
/// `AttachLayoutTree`, `ReattachLayoutTree`, `DetachLayoutTree`,
/// `DetachDocumentLayoutTree`; implemented beside the engine's mutation
/// policy). It borrows the engine only for the synchronous callback; the
/// attach operations lend a [`LayoutTreeBuilder`] for their walk.
pub struct LayoutTreeUpdate<'a> {
    pub(super) engine: &'a mut super::LayoutEngine,
    pub(super) operations: usize,
    pub(super) changed: bool,
}

impl<'a> LayoutTreeUpdate<'a> {
    pub(super) fn new(engine: &'a mut super::LayoutEngine) -> Self {
        Self {
            engine,
            operations: 0,
            changed: false,
        }
    }

    /// The number of operations run and whether any changed the tree.
    pub(super) fn Finish(self) -> (usize, bool) {
        (self.operations, self.changed)
    }
}

/// Synchronous DOM attachment capability for an engine-owned source tree:
/// Blink's LayoutTreeBuilderForElement / LayoutTreeBuilderForText
/// (core/dom/layout_tree_builder.cc) inside AttachLayoutTree.
///
/// This Rust boundary corresponds to Blink's AttachLayoutTree/LayoutTreeBuilder
/// attachment work. Every operation delegates to the existing translated
/// LayoutObjectTree builder; it introduces no reconciliation or layout algorithm.
/// The engine owns Update, its cleanup and tree lifetime. Callers cannot obtain
/// the underlying tree or start/end another transaction through this handle.
pub struct LayoutTreeBuilder<'a> {
    tree: &'a mut LayoutObjectTree,
    device_scale_factor: f64,
    hit_test_owner: Option<u64>,
    // AttachContext aliases to the already-attached native pseudo boxes.
    // Only this transaction retains them; this directory owns no geometry.
    overscroll_area_parents: std::collections::HashMap<u64, *mut LayoutObject>,
}

impl<'a> LayoutTreeBuilder<'a> {
    pub fn SelectedBrokenImageResourceId(
        &self,
        variants: &image_resource::platform_resources::BrokenImageResourceVariants,
    ) -> Option<u64> {
        let content = if self.device_scale_factor >= 2.0 {
            &variants.scale200
        } else {
            &variants.scale100
        };
        content.Metadata().map(|metadata| metadata.id)
    }

    pub fn UseBrokenImageResource(
        &self,
        object: &mut LayoutObject,
        variants: image_resource::platform_resources::BrokenImageResourceVariants,
    ) -> bool {
        if !object.IsLayoutImage() {
            return false;
        }
        let engine = unsafe { object.FactorySet().as_ref() }
            .expect("attached image or video retains its object engines")
            .Replaced();
        engine.UseBrokenImageResource(
            unsafe {
                &mut *std::ptr::from_mut(object)
                    .cast::<crate::internal::layout_replaced::LayoutReplaced>()
            },
            variants,
            self.device_scale_factor,
        )
    }

    /// Install ImageLoader's same ImageResourceContent owner on the native
    /// LayoutImage created or retained by this attachment transaction.
    pub fn UpdateHTMLImageResource(
        object: &mut LayoutObject,
        update: image_resource::ImageResourceContentUpdate,
    ) -> bool {
        // ImageLoader updates the LayoutImage of its own element
        // (core/loader/image_loader.cc UpdateLayoutObject:
        // `element_->GetLayoutObject()`); generated content (a pseudo
        // element's image) has no DOM node behind node_.
        if !object.IsLayoutImage() || object.DOMNodeHandle().is_none() {
            return false;
        }
        let engine = unsafe { object.FactorySet().as_ref() }
            .expect("attached image or video retains its object engines")
            .Replaced();
        engine.UpdateImageResource(
            unsafe {
                &mut *std::ptr::from_mut(object)
                    .cast::<crate::internal::layout_replaced::LayoutReplaced>()
            },
            update,
        )
    }

    pub fn UpdateVideoPosterResource(
        object: &mut LayoutObject,
        update: image_resource::ImageResourceContentUpdate,
    ) -> bool {
        if !object.IsVideo() {
            return false;
        }
        let engine = unsafe { object.FactorySet().as_ref() }
            .expect("attached image or video retains its object engines")
            .Replaced();
        engine.UpdateVideoPosterResource(
            unsafe {
                &mut *std::ptr::from_mut(object)
                    .cast::<crate::internal::layout_replaced::LayoutReplaced>()
            },
            update,
        )
    }

    /// Node::SetLayoutObject / LayoutObject `node_` for an attached object
    /// (core/dom/layout_tree_builder.cc CreateLayoutObject). Attachment
    /// already binds the node from the id it was created under, inside the
    /// TreeUpdate Document lease; this names the real handle explicitly for
    /// callers that hold it.
    pub fn SetNode(object: &mut LayoutObject, node: dom_node::Node) {
        object.SetDOMNode(node);
    }

    /// Record Document::documentElement() on the LayoutView this attach
    /// created or retained (Document::AttachLayoutTree attaches the document
    /// element as the view's child), so lease-free scroll readers can find
    /// the document element's box. `view` must be the LayoutView.
    pub fn SetDocumentElement(view: &mut LayoutObject, element: Option<dom_node::Node>) {
        let view = foundation::DynamicTo::<crate::internal::layout_view::LayoutView>(
            view as *const LayoutObject,
        );
        if let Some(view) = unsafe { view.as_ref() } {
            view.SetDocumentElementNode(element);
        }
    }

    /// Native attachment count, sampled around one construction call. This
    /// distinguishes a newly attached object from an in-place retained update.
    pub fn CreatedObjectCount(&self) -> usize {
        self.tree.UpdateStats().created
    }
    pub(crate) fn new(tree: &'a mut LayoutObjectTree) -> Self {
        Self::new_with_device_scale(tree, 1.0)
    }
    pub(crate) fn new_with_device_scale(
        tree: &'a mut LayoutObjectTree,
        device_scale_factor: f64,
    ) -> Self {
        Self {
            tree,
            device_scale_factor,
            hit_test_owner: None,
            overscroll_area_parents: Default::default(),
        }
    }

    /// Attachment-scoped alias to the same DOM generated-pseudo owner. Every
    /// created LayoutObject receives just its source Node identity link.
    pub fn WithGeneratedPseudoElementOwner<R>(
        &mut self,
        owner: u64,
        attach: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let previous = self.hit_test_owner.replace(owner);
        let result = attach(self);
        self.hit_test_owner = previous;
        result
    }
    pub fn BindOverscrollAreaParent(&mut self, area: u64, parent: *mut LayoutObject) {
        self.overscroll_area_parents.insert(area, parent);
    }
    pub fn OverscrollAreaParent(&self, area: u64) -> Option<*mut LayoutObject> {
        self.overscroll_area_parents.get(&area).copied()
    }
    /// Consume Style's per-node reattachment decision before creating inputs.
    pub fn Reattach(&mut self, node_ids: &[u64]) {
        self.tree.Reattach(node_ids);
    }

    /// LayoutTreeBuilderForElement::CreateLayoutObject for the root: the
    /// object takes `style` itself (LayoutObject::SetStyle,
    /// core/layout/layout_object.cc:2991-2995).
    pub fn CreateRootFromStyle(
        &mut self,
        id: u64,
        style: &StyleComputedStyle,
        resources: &crate::style_projection::StyleResourceBindings<'_>,
        image_resource_id: Option<u64>,
        debug_name: String,
    ) -> &mut LayoutObject {
        self.tree
            .CreateRoot(id, style, resources, image_resource_id, debug_name)
    }

    pub fn AddBoxFromStyle(
        &mut self,
        parent: &mut LayoutObject,
        id: u64,
        style: &StyleComputedStyle,
        resources: &crate::style_projection::StyleResourceBindings<'_>,
        image_resource_id: Option<u64>,
        debug_name: String,
        kind: NodeKind,
        style_generated: bool,
    ) -> &mut LayoutObject {
        self.TryAddBoxFromStyle(
            parent, id, style, resources, image_resource_id, debug_name, kind, style_generated,
        )
        .expect("internal box requires a compatible layout parent")
    }

    /// LayoutTreeBuilderForElement::CreateLayoutObject can decline to attach
    /// a DOM element or pseudo-element (core/dom/layout_tree_builder.cc:131-134).
    pub fn TryAddBoxFromStyle(
        &mut self,
        parent: &mut LayoutObject,
        id: u64,
        style: &StyleComputedStyle,
        resources: &crate::style_projection::StyleResourceBindings<'_>,
        image_resource_id: Option<u64>,
        debug_name: String,
        kind: NodeKind,
        style_generated: bool,
    ) -> Option<&mut LayoutObject> {
        self.tree
            .AddBox(
                parent,
                id,
                style,
                resources,
                image_resource_id,
                debug_name,
                kind,
                style_generated,
            )
            .map(|object| object.WithHitTestNodeOwner(self.hit_test_owner))
    }

    pub fn AddReplacedFromStyle(
        &mut self,
        parent: &mut LayoutObject,
        id: u64,
        style: &StyleComputedStyle,
        resources: &crate::style_projection::StyleResourceBindings<'_>,
        image_resource_id: Option<u64>,
        debug_name: String,
        kind: NodeKind,
    ) -> &mut LayoutObject {
        self.tree
            .AddReplaced(parent, id, style, resources, image_resource_id, debug_name, kind)
            .WithHitTestNodeOwner(self.hit_test_owner)
    }

    pub fn AddGeneratedReplacedFromStyle(
        &mut self,
        parent: &mut LayoutObject,
        id: u64,
        style: &StyleComputedStyle,
        resources: &crate::style_projection::StyleResourceBindings<'_>,
        image_resource_id: Option<u64>,
        style_image: *mut layout_style::style::style_image::StyleImage,
        list_marker_image: bool,
        debug_name: String,
    ) -> &mut LayoutObject {
        self.tree
            .AddGeneratedReplaced(
                parent,
                id,
                style,
                resources,
                image_resource_id,
                style_image,
                list_marker_image,
                debug_name,
            )
            .WithHitTestNodeOwner(self.hit_test_owner)
    }

    /// FirstLetterPseudoElement::AttachFirstLetterTextLayoutObjects
    /// (core/dom/first_letter_pseudo_element.cc:477-520). The Text node
    /// owns the remaining part, even when its range is empty.
    pub fn AttachFirstLetterTextLayoutObjects(
        &mut self,
        parent: &mut LayoutObject,
        letter: &mut LayoutObject,
        pseudo: dom_node::Node,
        letter_id: u64,
        remaining_id: u64,
        text: &str,
        split: u32,
        name: &str,
        style: &StyleComputedStyle,
        resources: &crate::style_projection::StyleResourceBindings<'_>,
        generated: bool,
    ) -> &mut LayoutObject {
        use crate::internal::layout_object_factory_set::FirstLetterText;
        let style = (!std::ptr::eq(parent.StyleRef(), style)).then_some((style, resources));
        self.tree.AddTextFragment(
            letter, letter_id, text.to_owned(), "::first-letter-text".into(), None, true,
            Some(FirstLetterText { pseudo, split, remaining: false }),
        ).WithHitTestNodeOwner(self.hit_test_owner);
        self.tree.AddTextFragment(
            parent, remaining_id, text.to_owned(), name.into(), style, generated,
            Some(FirstLetterText { pseudo, split, remaining: true }),
        ).WithHitTestNodeOwner(self.hit_test_owner)
    }

    /// core/style/content_data.cc:116-126. The inline factory constructs
    /// the counter. Its value follows the document order after attachment.
    pub fn AddCounter(
        &mut self,
        parent: &mut LayoutObject,
        id: u64,
        debug_name: String,
        data: &foundation::Persistent<layout_style::style::content_data::CounterContentData>,
        style: &StyleComputedStyle,
        resources: &crate::style_projection::StyleResourceBindings<'_>,
    ) {
        let style = (!std::ptr::eq(parent.StyleRef(), style)).then_some((style, resources));
        self.tree.AddCounter(parent, id, debug_name, style, data)
            .WithHitTestNodeOwner(self.hit_test_owner);
    }

    /// LayoutTreeBuilderForText with the text's own ComputedStyle; a style
    /// that is the parent's own is taken from the parent.
    pub fn AddTextFromStyle(
        &mut self,
        parent: &mut LayoutObject,
        id: u64,
        text: String,
        debug_name: String,
        style: &StyleComputedStyle,
        resources: &crate::style_projection::StyleResourceBindings<'_>,
        style_generated: bool,
    ) -> &mut LayoutObject {
        let style = (!std::ptr::eq(parent.StyleRef(), style)).then_some((style, resources));
        self.tree
            .AddText(parent, id, text, debug_name, style, style_generated)
            .WithHitTestNodeOwner(self.hit_test_owner)
    }

    /// Element::RebuildLayoutTree, element.cc6142-6147. The source input
    /// projection below revisits every whitespace child of this attachment.
    pub fn BeginElementLayoutTreeAttachment(object: &mut LayoutObject) {
        if object.WhitespaceChildrenMayChange() {
            object.SetWhitespaceChildrenMayChange(false);
        }
    }
    /// Element::AttachLayoutTree/RebuildLayoutTree, cc4888/6189/6336-6339.
    /// Called by the existing element-by-element producer after its children.
    pub fn FinishElementLayoutTreeAttachment(object: &mut LayoutObject) {
        object.HandleSubtreeModifications();
    }

    /// LayoutTreeBuilderForText for a LayoutText that takes its
    /// LayoutTreeBuilder parent's style (Text::RecalcTextStyle,
    /// core/dom/text.cc).
    pub fn AddText(
        &mut self,
        parent: &mut LayoutObject,
        id: u64,
        text: String,
        debug_name: String,
        style_generated: bool,
    ) -> &mut LayoutObject {
        self.tree
            .AddText(parent, id, text, debug_name, None, style_generated)
            .WithHitTestNodeOwner(self.hit_test_owner)
    }

    /// WhitespaceAttacher::DidVisitElement (core/dom/whitespace_attacher.cc:89-108).
    pub fn DidVisitElement(&mut self, parent: &mut LayoutObject, id: u64) -> bool {
        self.tree.DidVisitElement(parent, id)
    }

    pub fn NeedsCollapsibleWhitespace(&self, parent: &LayoutObject) -> bool {
        self.tree.NeedsCollapsibleWhitespace(parent)
    }
}
