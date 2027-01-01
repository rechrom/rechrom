#![allow(non_snake_case)]

use crate::internal::{
    layout_input::NodeKind,
    layout_object::LayoutObject,
    layout_object_builder::LayoutObjectTree,
};
use layout_style::style::computed_style::ComputedStyle as StyleComputedStyle;

/// A synchronous projection into Layout's resident tree. The parent and
/// builder are borrowed only for this call. No command buffer or snapshot.
pub type AttachChildren<'a> = &'a mut dyn FnMut(&mut LayoutTreeBuilder<'_>, &mut LayoutObject);

/// Document::Initialize / UpdateStyleAndLayoutTree / Shutdown
/// (core/dom/document.cc:3292-3306,2625-2672,3315-3428).
/// The document selects dirty roots. Layout owns the view and decides
/// whether the requested attachment context can be reused.
pub enum LayoutTreeUpdate<'a> {
    /// Create only the document's root when a frame installs a new view.
    Initialize,
    /// Attach the document's children below its new or retained LayoutView.
    Attach(AttachChildren<'a>),
    /// No dirty roots. Run the projection only if this engine has no view.
    EnsureAttached(AttachChildren<'a>),
    /// Element::RebuildLayoutTree (element.cc:6096-6186). A missing parent
    /// declines the request so DOM can retry at a wider attachment root.
    Rebuild {
        node_id: u64,
        parent_id: u64,
        attach: AttachChildren<'a>,
    },
    /// Keep the element itself and visit its clean children in place.
    RebuildChildren {
        node_id: u64,
        parent_id: u64,
        style: &'a StyleComputedStyle,
        can_visit: &'a dyn Fn(u64, &StyleComputedStyle) -> bool,
        attach: AttachChildren<'a>,
    },
    Detach(u64),
    DetachDocument,
    SetText { node_id: u64, value: &'a str },
    /// Element::RecalcOwnStyle / Text::RecalcTextStyle -> LayoutObject::SetStyle
    /// (core/dom/element.cc, core/dom/text.cc, core/layout/layout_object.cc:
    /// 2991-3030): the element's new ComputedStyle, borrowed from its DOM
    /// owner, installed on its resident LayoutObjects and the LayoutTexts that
    /// take it, with the document resource bindings Blink keeps beside the
    /// style. `retain_layout_result` names the paint-only lifecycle
    /// (LocalFrameView::UpdateLifecyclePhases without layout): only a
    /// StyleDifference that keeps geometry is admitted, on the resident
    /// result.
    SetStyle {
        node_id: u64,
        style: &'a StyleComputedStyle,
        resources: &'a crate::style_projection::StyleResourceBindings<'a>,
        retain_layout_result: bool,
    },
    /// LayoutObject::UpdateFromElement (core/layout/layout_object.h, the
    /// LayoutImage / LayoutVideo / form-control overrides) with the
    /// Element::AttributeChanged / resource-observer layout invalidation
    /// (SetNeedsLayoutAndIntrinsicWidthsRecalcAndFullPaintInvalidation(
    /// kAttributeChanged)): element state the LayoutObject reads from its
    /// node changed without a ComputedStyle change.
    UpdateFromElement {
        node_id: u64,
    },
    /// LayoutObject::FirstLineStyleWithoutFallback (layout_object.cc:4497-4548)
    /// after the attachment transaction has established block and inline parents.
    ResolveFirstLineStyles(
        &'a mut dyn FnMut(
            layout_style::style::computed_style::FirstLineStyleRequest<'_>,
        ) -> Option<foundation::Persistent<StyleComputedStyle>>,
    ),
    /// Document::InvalidatePendingSVGResources (core/dom/document.cc:
    /// 3279-3285) for one entry the DOM scheduled, with the SVGElement
    /// notifications Blink's DOM sends straight to a resource LayoutObject
    /// (SVG{ClipPath,Mask,Gradient,Pattern}Element::SvgAttributeChanged /
    /// ChildrenChanged -> LayoutSVGResourceContainer::InvalidateCache,
    /// SVGStopElement::DidRecalcStyle, SVGFilterElement::
    /// InvalidateFilterChain / PrimitiveAttributeChanged,
    /// InvalidateAncestorChainResources) and LocalSVGResource::TargetChanged
    /// (svg_resource.cc:217-228). Unlike `UpdateFromElement` it never marks
    /// the resource for layout: InvalidateCache only drops the resource's
    /// caches and invalidates its clients.
    SVGResourceInvalidation(&'a crate::internal::svg_resource_hooks::SVGResourceInvalidation),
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

    // Document::Initialize (document.cc:3298-3306). There can be no
    // document element yet. The view belongs to the Document, never <html>.
    pub(super) fn AttachDocument(
        &mut self,
        document: &super::LayoutDocument,
        children: Option<AttachChildren<'_>>,
    ) {
        let style = document.ViewportStyle().map_or_else(
            || {
                // Before the first style update only the initial values are
                // available. A LayoutView still requires StyleForViewport's
                // block display, stacking context and viewport overflow.
                let initial = unsafe { &*StyleComputedStyle::GetInitialStyleSingleton() };
                let mut builder = layout_style::style::computed_style::ComputedStyleBuilder::from_style(initial);
                builder.SetViewportDefaults();
                builder.TakeStyle()
            },
            |style| style.Get().cast_const(),
        );
        let resources = crate::style_projection::StyleResourceBindings::FromParts(&None);
        let view = self.tree.CreateRoot(
            document.Node(document.Root()).Id(),
            unsafe { &*style },
            &resources,
            None,
            String::new(),
        ) as *mut LayoutObject;
        // The tree owns the stable heap allocation. As in UpdateSubtree,
        // the builder only appends under this parent during the callback.
        let view = unsafe { &mut *view };
        Self::SetNode(view, document.RootHandle());
        if let Some(children) = children {
            Self::BeginElementLayoutTreeAttachment(view);
            Self::SetDocumentElement(
                view,
                document.DocumentElement().map(|index| document.NodeHandle(index)),
            );
            children(self, view);
            Self::FinishElementLayoutTreeAttachment(view);
        }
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
