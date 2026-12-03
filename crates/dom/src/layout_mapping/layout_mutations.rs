#![allow(non_snake_case)]

use crate::{Document, UserInteractionState, DOM};
use layout::values::LayoutEditingState;
use layout::values::{CompatibilityMode as LayoutCompatibilityMode, ConstraintSpace, Offset};
use layout::mutation::LayoutMutation;
use std::rc::Rc;

// DOM owns style/input state. Chromium tree ownership and application of these
// synchronous mutation events belong to the Page's LayoutEngine.
//
// Kept: Document's LayoutTreeBuilder methods (core/dom/document.cc
// UpdateStyleAndLayoutTree, DetachLayoutTree; Element::AttachLayoutTree).
// Blink declares them on Document itself; here the Document arena lives in
// `dom_node`, below Layout, so the methods that hand LayoutMutations to the
// LayoutEngine are this extension trait on it, in the crate above Layout.
// Callers bring it into scope with `use dom::DOMLayoutMutations`.
//
// Each receiver gets the Document borrowed shared with the mutation, so the
// caller passes it straight to `LayoutEngine::Apply(document, mutation)`:
// Blink's Layout runs inside Document's lifecycle and reads the live nodes
// (LayoutObject::GetNode) without mutating the DOM tree. The emitters hold
// no `&mut` borrow of the Document while a receiver runs.
pub trait DOMLayoutMutations {
    fn DetachLayoutTree(&self, receive: impl FnMut(&Document, LayoutMutation<'_>));
    fn EmitLayoutMutations(
        &mut self,
        interaction: &UserInteractionState,
        receive: impl FnMut(&Document, LayoutMutation<'_>) -> bool,
    );
    fn EmitPaintStyle(&self, node_id: u64, receive: impl FnMut(&Document, LayoutMutation<'_>)) -> bool;
    fn EmitGeometryInput(
        &self,
        node_id: u64,
        interaction: &UserInteractionState,
        receive: impl FnMut(&Document, LayoutMutation<'_>) -> bool,
    ) -> bool;
    fn EmitPaintInputs(
        &self,
        node_id: u64,
        interaction: &UserInteractionState,
        receive: impl FnMut(&Document, LayoutMutation<'_>) -> bool,
    ) -> bool;
    fn EmitScrollOffset(
        &mut self,
        node_id: u64,
        offset: Offset,
        scroll_type: layout_style::style::scroll_enums::mojom::blink::ScrollType,
        receive: impl FnMut(&Document, LayoutMutation<'_>) -> bool,
    ) -> bool;
    fn EmitEditing(&self, node_id: u64, receive: impl FnMut(&Document, LayoutMutation<'_>)) -> bool;
    fn EmitEditingState(
        &self,
        state: Rc<LayoutEditingState>,
        receive: impl FnMut(&Document, LayoutMutation<'_>),
    );
    fn EmitConstraints(&self, space: &ConstraintSpace, receive: impl FnMut(&Document, LayoutMutation<'_>));
}

impl DOMLayoutMutations for DOM {
    /// Document::Shutdown -> Document::DetachLayoutTree
    /// (core/dom/document.cc:3315-3428, DetachLayoutTree at 3428): Layout
    /// destroys the LayoutView and the whole resident tree now, before
    /// StyleEngine::DidDetach.
    fn DetachLayoutTree(&self, mut receive: impl FnMut(&Document, LayoutMutation<'_>)) {
        receive(self.GetDocument(), LayoutMutation::TreeUpdate(&mut |update| {
            update.DetachDocumentLayoutTree()
        }));
    }

    /// Document::UpdateStyleAndLayoutTree's layout-tree stage
    /// (core/dom/document.cc:2625-2672): element-local style inputs, then
    /// Element::RebuildLayoutTree per dirty root, else the whole-document
    /// AttachLayoutTree.
    fn EmitLayoutMutations(
        &mut self,
        interaction: &UserInteractionState,
        mut receive: impl FnMut(&Document, LayoutMutation<'_>) -> bool,
    ) {
        // Metadata follows the same local DOM mutation/recalc notification.
        // Absent objects need no cache entry: their next attachment receives
        // current facts directly from the canonical node owner.
        let editing_nodes = self
            .GetDocument()
            .StyleState()
            .editing_input_nodes
            .iter()
            .copied()
            .collect::<Vec<_>>();
        for id in editing_nodes {
            if let Some(node) = self.GetDocument().FindNodeById(id) {
                receive(self.GetDocument(), LayoutMutation::EditingNodeFacts {
                    node_id: id,
                    facts: self.GetDocument().EditingNodeFacts(node),
                });
            }
        }
        self.GetDocumentMut()
            .StyleStateMut()
            .editing_input_nodes
            .clear();
        let state = self.GetDocument().StyleState();
        let mut trace = browser_tracing::span("layout", "DOM.EmitLayoutMutations");
        trace.set(
            "requires_tree",
            state.layout_inputs_require_tree as u8 as f64,
        );
        trace.set("attachment_roots", state.layout_tree_roots.len() as f64);
        trace.set("reattach_nodes", state.layout_reattach_nodes.len() as f64);
        trace.set("reattach", state.impact.reattach as u8 as f64);
        trace.set(
            "paint_requires_export",
            state.paint_style_requires_export as u8 as f64,
        );
        trace.set("layout_style_nodes", state.layout_style_nodes.len() as f64);
        trace.set("paint_style_nodes", state.paint_style_nodes.len() as f64);
        // Style/layout can already have consumed attachment inputs during a
        // synchronous query while the frame's paint impact remains pending.
        // Blink's LayoutView exists from Document::Initialize on
        // (document.cc:3292-3306), so with no layout-tree work pending
        // Document::UpdateStyleAndLayoutTree attaches nothing. Layout knows
        // whether its LayoutView is resident; a new engine still attaches the
        // whole document in the same transaction.
        if !state.layout_inputs_require_tree
            && state.layout_tree_roots.is_empty()
            && state.layout_reattach_nodes.is_empty()
            && state.layout_style_nodes.is_empty()
            && state.geometry_input_nodes.is_empty()
        {
            let owner: &DOM = self;
            receive(owner.GetDocument(), LayoutMutation::TreeUpdate(&mut |update| {
                if !update.HasLayoutView() {
                    super::AttachLayoutTree(owner, interaction, update);
                }
            }));
            return;
        }
        // Paint impact remains pending until frame commit. Only unconsumed
        // attachment/style inputs decide whether this layout needs a rebuild.
        // Element::RecalcOwnStyle applies ordinary SetStyle updates even when
        // another element in the same lifecycle needs layout-tree attachment.
        // Keep those two work lists independent: one structural root must not
        // turn every unrelated style input into a subtree transaction.
        let can_apply_local = !state.layout_inputs_require_tree;
        let reattach_nodes = state.layout_reattach_nodes.clone();
        let can_consume_unrepresented_geometry =
            can_apply_local && state.layout_tree_roots.is_empty() && reattach_nodes.is_empty();
        // Style publishes this work in its parent-first recalc order. Preserve
        // that source order instead of recovering it from the DOM afterward.
        let mut nodes = state.layout_style_nodes.iter().copied().collect::<Vec<_>>();
        let mut needs_parent_sort = false;
        for &id in &state.geometry_input_nodes {
            if !state.layout_style_nodes.contains(&id) {
                nodes.push(id);
                needs_parent_sort = true;
            }
        }
        trace.set("requires_parent_sort", needs_parent_sort as u8 as f64);
        let document = self.GetDocument();
        if needs_parent_sort {
            // Geometry-only updates can enter outside Style traversal. Mixed
            // work retains the conservative parent-first fallback.
            nodes.sort_by_cached_key(|&id| {
                let mut depth = 0;
                let mut node = document.FindNodeById(id);
                while let Some(index) = node {
                    depth += 1;
                    node = document.FlatTreeParentElement(index);
                }
                (depth, id)
            });
        }
        let mut locally_applied = Vec::new();
        let mut local_attempts = 0;
        let mut unrepresented_geometry = 0;
        if can_apply_local {
            for id in nodes {
                if reattach_nodes.contains(&id) {
                    continue;
                }
                local_attempts += 1;
                // A geometry-only notification for an element suppressed by
                // display:none has no resident LayoutObject to update. Blink
                // consumes that notification without reattaching an ancestor;
                // a later style/display transition schedules its own tree
                // work. Generated pseudos remain structural because they may
                // still own exported layout objects.
                let geometry_has_no_layout_consumer = can_consume_unrepresented_geometry
                    && state.geometry_input_nodes.contains(&id)
                    && !state.layout_style_nodes.contains(&id)
                    && document
                        .FindNodeById(id)
                        .and_then(|index| document.ResolvedStyleFor(index))
                        .is_some_and(|resolved| {
                            !resolved.generates_box
                                && resolved.before.is_none()
                                && resolved.after.is_none()
                                && resolved.first_letter.is_none()
                                && resolved.placeholder.is_none()
                                && resolved.marker.is_none()
                        });
                let geometry_only = state.geometry_input_nodes.contains(&id)
                    && !state.layout_style_nodes.contains(&id);
                let applied = geometry_has_no_layout_consumer
                    || if geometry_only {
                        self.EmitGeometryInput(id, interaction, |document, mutation| match mutation {
                            LayoutMutation::PaintInput {
                                node_id,
                                style,
                                resources,
                                element,
                            } => receive(document, LayoutMutation::NodeInput {
                                node_id,
                                style,
                                resources,
                                element,
                            }),
                            _ => unreachable!("EmitGeometryInput emits a typed node input"),
                        })
                    } else {
                        self.EmitPaintInputs(id, interaction, |document, mutation| match mutation {
                            LayoutMutation::PaintInput {
                                node_id,
                                style,
                                resources,
                                element,
                            } => receive(document, LayoutMutation::NodeInput {
                                node_id,
                                style,
                                resources,
                                element,
                            }),
                            _ => unreachable!("EmitPaintInputs emits typed node inputs"),
                        })
                    };
                if applied {
                    unrepresented_geometry += geometry_has_no_layout_consumer as usize;
                    locally_applied.push(id);
                }
            }
        }
        if !locally_applied.is_empty() {
            let state = self.GetDocumentMut().StyleStateMut();
            for id in &locally_applied {
                state.layout_style_nodes.remove(id);
                state.geometry_input_nodes.remove(id);
            }
        }
        trace.set("local_inputs_attempted", local_attempts as f64);
        trace.set("local_inputs_applied", locally_applied.len() as f64);
        trace.set(
            "geometry_inputs_without_layout_object",
            unrepresented_geometry as f64,
        );
        let state = self.GetDocument().StyleState();
        let has_pending_attachment = state.layout_inputs_require_tree
            || !state.layout_tree_roots.is_empty()
            || !state.layout_reattach_nodes.is_empty()
            || !state.layout_style_nodes.is_empty()
            || !state.geometry_input_nodes.is_empty();
        let mut accepted = !locally_applied.is_empty() && !has_pending_attachment;
        if !accepted && !state.layout_inputs_require_tree {
            accepted =
                super::persistent_tree_builder::RebuildLayoutTree(self, interaction, &mut receive);
        }
        if !accepted {
            // The whole-document attach always applies.
            let owner: &DOM = self;
            receive(owner.GetDocument(), LayoutMutation::TreeUpdate(&mut |update| {
                super::AttachLayoutTree(owner, interaction, update)
            }));
            accepted = true;
        }
        if accepted {
            let state = self.GetDocumentMut().StyleStateMut();
            state.layout_inputs_require_tree = false;
            state.layout_tree_roots.clear();
            state.layout_reattach_nodes.clear();
            state.layout_style_nodes.clear();
            state.geometry_input_nodes.clear();
        }
    }

    /// Emit the resolved style for one element whose animation sample contains
    /// only non-geometric paint properties. LayoutEngine still validates the
    /// resident source object before accepting the targeted update.
    fn EmitPaintStyle(
        &self,
        node_id: u64,
        mut receive: impl FnMut(&Document, LayoutMutation<'_>),
    ) -> bool {
        let document = self.GetDocument();
        let Some(resources) = document.SVGResources() else {
            return false;
        };
        let Some(index) = document.FindNodeById(node_id) else {
            return false;
        };
        let Some(resolved) = document.ResolvedStyleFor(index) else {
            return false;
        };
        let style = resolved.computed_style_owner.Get();
        let Some(style) = (unsafe { style.as_ref() }) else {
            return false;
        };
        let clip_resources = super::layout_object_tree_builder::svg_clip_resource_binding(
            style,
            resources,
            document.SVGResourceScope(index),
        );
        let resolved_resources = document.ResolvedStyleResourcesFor(index);
        let svg_filter_graphs = document.SVGFilterGraphs().unwrap();
        let replaced_image_shader = None;
        let style_resources = layout::values::StyleResourceBindings::FromParts(
            svg_filter_graphs,
            &clip_resources,
            &resolved_resources.svg_mask_resource,
            resolved_resources.svg_pattern_content_target,
            &resolved_resources.svg_fill_server,
            &resolved_resources.svg_stroke_server,
            &resolved_resources.svg_markers,
            &replaced_image_shader,
        );
        receive(document, LayoutMutation::PaintStyle {
            node_id,
            style,
            resources: &style_resources,
            clip_resource_version: resources.version,
        });
        true
    }

    /// Deliver an element's geometry metadata without projecting inherited
    /// style onto its text children. Blink's local geometry notifications
    /// (including scroll offset and replaced-resource facts) target the
    /// element's existing LayoutObject. A whitespace text child may
    /// legitimately have no LayoutObject and cannot reject that update.
    fn EmitGeometryInput(
        &self,
        node_id: u64,
        interaction: &UserInteractionState,
        receive: impl FnMut(&Document, LayoutMutation<'_>) -> bool,
    ) -> bool {
        EmitPaintInputsWithTextChildren(self, node_id, interaction, false, receive)
    }

    /// Deliver ordinary paint/style input and inherited text-child style to
    /// resident objects. Unlike a geometry-only notification, a parent style
    /// update must refresh the existing text LayoutObjects which inherit it.
    fn EmitPaintInputs(
        &self,
        node_id: u64,
        interaction: &UserInteractionState,
        receive: impl FnMut(&Document, LayoutMutation<'_>) -> bool,
    ) -> bool {
        EmitPaintInputsWithTextChildren(self, node_id, interaction, true, receive)
    }

    /// Return whether a live DOM node was found and a scroll mutation emitted.
    /// A receiver can separately inspect its source engine's application result.
    fn EmitScrollOffset(
        &mut self,
        node_id: u64,
        offset: Offset,
        scroll_type: layout_style::style::scroll_enums::mojom::blink::ScrollType,
        mut receive: impl FnMut(&Document, LayoutMutation<'_>) -> bool,
    ) -> bool {
        if !self.SetScrollOffset(node_id, offset) {
            return false;
        }
        let applied = receive(self.GetDocument(), LayoutMutation::ScrollOffset {
            node_id,
            offset,
            scroll_type,
        });
        if applied {
            // SetScrollOffset also records the generic NodeInput fallback used
            // when no resident ScrollableArea accepts this mutation. Once the
            // owning LayoutEngine has consumed the dedicated scroll mutation,
            // retaining that fallback would replay the same offset on the next
            // unrelated style lifecycle and spuriously dirty Layout.
            self.GetDocumentMut()
                .StyleStateMut()
                .geometry_input_nodes
                .remove(&node_id);
        }
        applied
    }

    fn EmitEditing(&self, node_id: u64, mut receive: impl FnMut(&Document, LayoutMutation<'_>)) -> bool {
        if self.GetDocument().FindNodeById(node_id).is_none() {
            return false;
        }
        receive(self.GetDocument(), LayoutMutation::Editing { node_id });
        true
    }

    fn EmitEditingState(
        &self,
        state: Rc<LayoutEditingState>,
        mut receive: impl FnMut(&Document, LayoutMutation<'_>),
    ) {
        receive(self.GetDocument(), LayoutMutation::EditingState(state));
    }

    fn EmitConstraints(
        &self,
        space: &ConstraintSpace,
        mut receive: impl FnMut(&Document, LayoutMutation<'_>),
    ) {
        // Document mode is parser-owned semantic state, while viewport and
        // platform inputs come from the Page host.  Resolve them at this DOM →
        // Layout boundary so callers cannot accidentally lay out a quirks
        // document with the host's default standards-mode constraint.
        let mut resolved = space.clone();
        resolved.compatibility_mode = match self.GetDocument().GetCompatibilityMode() {
            crate::persistent_document::CompatibilityMode::kNoQuirks => {
                LayoutCompatibilityMode::kStandards
            }
            crate::persistent_document::CompatibilityMode::kLimitedQuirks => {
                LayoutCompatibilityMode::kLimitedQuirks
            }
            crate::persistent_document::CompatibilityMode::kQuirks => {
                LayoutCompatibilityMode::kQuirks
            }
        };
        receive(self.GetDocument(), LayoutMutation::Constraints(&resolved));
    }
}

/// Deliver ordinary paint-only style and source theme state to resident
/// objects. Text uses its resolved flat-tree parent's style, exactly as
/// AppendChildren does during attachment. Generated/flattened sources keep
/// the ordinary export path until their separate source can be retained.
fn EmitPaintInputsWithTextChildren(
    owner: &DOM,
    node_id: u64,
    interaction: &UserInteractionState,
    include_text_children: bool,
    mut receive: impl FnMut(&Document, LayoutMutation<'_>) -> bool,
) -> bool {
    use crate::persistent_document::{DOMNamespace, DOMNodeType};
    let document = owner.GetDocument();
    let Some(resources) = document.SVGResources() else {
        return false;
    };
    let Some(index) = document.FindNodeById(node_id) else {
        return false;
    };
    let Some(resolved) = document.ResolvedStyleFor(index) else {
        return false;
    };
    if document.Node(index).Namespace() != DOMNamespace::kHTML
        || resolved.display_contents
        || !resolved.own_generates_box
        || resolved.first_letter.is_some()
        || resolved.marker.is_some()
    {
        return false;
    }
    let style = resolved.computed_style_owner.Get();
    let Some(style) = (unsafe { style.as_ref() }) else {
        return false;
    };
    let clip_resources = super::layout_object_tree_builder::svg_clip_resource_binding(
        style,
        resources,
        document.SVGResourceScope(index),
    );
    let resolved_resources = document.ResolvedStyleResourcesFor(index);
    let svg_filter_graphs = document.SVGFilterGraphs().unwrap();
    let replaced_image_shader = None;
    let style_resources = layout::values::StyleResourceBindings::FromParts(
        svg_filter_graphs,
        &clip_resources,
        &resolved_resources.svg_mask_resource,
        resolved_resources.svg_pattern_content_target,
        &resolved_resources.svg_fill_server,
        &resolved_resources.svg_stroke_server,
        &resolved_resources.svg_markers,
        &replaced_image_shader,
    );
    let element = super::persistent_tree_builder::ElementMetadata(
        document,
        index,
        interaction,
        style.ImageOrientation()
            == foundation::RespectImageOrientationEnum::kRespectImageOrientation,
    );
    if !receive(document, LayoutMutation::PaintInput {
        node_id,
        style,
        resources: &style_resources,
        element: Some(element),
    }) {
        return false;
    }
    if !include_text_children {
        return true;
    }
    for &child in super::persistent_tree_builder::AttachmentChildren(document, index).iter() {
        let node = document.Node(child);
        if node.Type() == DOMNodeType::kText
            && !node.Data().is_empty()
            && !receive(document, LayoutMutation::PaintInput {
                node_id: node.Id(),
                style,
                resources: &style_resources,
                element: None,
            })
        {
            return false;
        }
    }
    true
}
