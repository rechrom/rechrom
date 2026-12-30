//! Call-scoped LayoutObject virtual adapters; no projected tree is retained.
//!
//! Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! Source: layout_object.cc:4524-4544,4602-4610; layout_block.cc:378-403;
//! layout_replaced.cc:129-237; layout_image.cc:377-392;
//! layout_inline.cc:597-697,834-844; layout_text_control_single_line.cc:39-75;
//! layout_text_control_multi_line.cc:31-53; layout_text_control.cc:79-93;
//! layout_embedded_content.cc:176-191,205-313.
use super::{ResidentFragment, ResidentQueryServices};
use crate::{
    core::{
        layout::{
            hit_test_location::HitTestLocation,
            hit_test_phase::HitTestPhase,
            hit_test_result::{HitTestResult, HitTestResultRequest, HitTestNode},
            layout_embedded_content_hit_test::ChildFrameView,
            layout_inline,
            native_hit_test::{self, NativeHitTestRequiredPort, NativeHitTestResult},
        },
        paint::box_fragment_painter::{
            BoxFragmentPainter, InlineCursor, LayoutObject, ResidentFragmentItem,
        },
    },
    platform::geometry::{contoured_rect::ContouredRectHitTest, path::PathHitTest},
};
use foundation::{
    layout_hit_test::LayoutHitTestKind as Kind, PhysicalOffset, PhysicalRect, PhysicalSize,
};
use ::layout::result::{FragmentCursor, NativeHitTestCursor, NativeHitTestInlineItem, NativeHitTestTarget};
use ::layout::result::PaintFragmentCursor;

/// Source layout_box_hot.cc:35-68. Layout owns selection of the native
/// overflow rectangle; Interaction owns the HitTestLocation intersection.
/// `source` must be a LayoutBox, just as the source method requires.
pub fn MayIntersect(
    source: NativeHitTestCursor<'_>,
    result: &HitTestResult<'_, ()>,
    location: &HitTestLocation,
    offset: PhysicalOffset,
) -> bool {
    source
        .MayIntersectRect(result.GetHitTestRequest().IsHitTestVisualOverflow())
        .is_none_or(|mut overflow| {
            overflow.Move(&offset);
            location.Intersects(&overflow)
        })
}

/// A stack-local view of the same resident LayoutObject and PhysicalFragment.
/// The remaining virtual subclasses require their specific source adapter;
/// construction reports that requirement before any result is mutated.
pub struct ResidentNativeHitTestSource<'a> {
    source: NativeHitTestCursor<'a>,
    root: PaintFragmentCursor<'a>,
    services: &'a ResidentQueryServices<'a>,
    fragment: Option<ResidentFragment<'a>>,
    inline_parent: Option<&'a ResidentInlineParent>,
    text_control: Option<ResidentTextControlNodes>,
    embedded_owner: Option<HitTestNode>,
}
struct ResidentTextControlNodes {
    control: HitTestNode,
    editor: HitTestNode,
    container: Option<HitTestNode>,
}
impl<'a> ResidentNativeHitTestSource<'a> {
    pub fn new(
        root: PaintFragmentCursor<'a>,
        source: NativeHitTestCursor<'a>,
        services: &'a ResidentQueryServices<'a>,
    ) -> Result<Self, NativeHitTestRequiredPort> {
        let fragment = match source.Target() {
            NativeHitTestTarget::Base(_) | NativeHitTestTarget::Hidden(_) => None,
            NativeHitTestTarget::Physical {
                kind:
                    Kind::Block
                    | Kind::Replaced
                    | Kind::Image
                    | Kind::SvgRoot
                    | Kind::EmbeddedContent
                    | Kind::TextControlSingleLine
                    | Kind::TextControlMultiLine,
                fragment,
                ..
            } => fragment
                .map(|fragment| {
                    let expected: &::layout::result::PhysicalFragment =
                        fragment;
                    let cursor = root
                        .ForPaintObject(source.PaintIdentity())
                        .filter(|cursor| {
                            cursor
                                .Cursor()
                                .PhysicalFragment()
                                .is_some_and(|actual| std::ptr::eq(actual, expected))
                        })
                        .ok_or(NativeHitTestRequiredPort::MissingPaintFragment {
                            layout_identity: source.Identity(),
                        })?;
                    Ok(ResidentFragment::new(cursor, services))
                })
                .transpose()?,
            NativeHitTestTarget::Inline(_) | NativeHitTestTarget::Svg { .. } => None,
            target => return Err(NativeHitTestRequiredPort::Special(target.Kind())),
        };
        if matches!(
            source.Kind(),
            Kind::Replaced | Kind::Image | Kind::EmbeddedContent | Kind::SvgRoot
        ) && fragment.is_none()
        {
            return Err(NativeHitTestRequiredPort::MissingPaintFragment {
                layout_identity: source.Identity(),
            });
        }
        let text_control = if matches!(
            source.Kind(),
            Kind::TextControlSingleLine | Kind::TextControlMultiLine
        ) {
            // LayoutTextControl::InnerEditorElement and
            // LayoutTextControlSingleLine::ContainerElement
            // (layout_text_control_single_line.cc:39-75,
            // layout_text_control_multi_line.cc:44-47): the control's actual
            // UA shadow nodes, read from the DOM owner of its GetNode().
            let object = SourceObject(source);
            let control = services
                .ResolveLayoutObject(object)
                .ok_or(NativeHitTestRequiredPort::TextControl)?;
            let single_line = source.Kind() == Kind::TextControlSingleLine;
            let (editor, container) = services
                .nodes
                .Context()
                .Read(control.node, |document, index| {
                    (
                        document
                            .TextControlInnerEditorElement(index)
                            .map(|editor| document.NodeHandle(editor)),
                        single_line
                            .then(|| document.TextControlContainerElement(index))
                            .flatten()
                            .map(|container| document.NodeHandle(container)),
                    )
                })
                .ok_or(NativeHitTestRequiredPort::TextControl)?;
            let resolve = |node: dom::Node| {
                services
                    .ResolveDOMNode(node)
                    .ok_or(NativeHitTestRequiredPort::TextControl)
            };
            Some(ResidentTextControlNodes {
                control,
                editor: resolve(editor.ok_or(NativeHitTestRequiredPort::TextControl)?)?,
                container: container.map(resolve).transpose()?,
            })
        } else {
            None
        };
        // Source layout_embedded_content.cc:222,236: the original GetNode
        // owner, independently of NodeForHitTest's result retargeting.
        let embedded_owner = if source.Kind() == Kind::EmbeddedContent {
            Some(
                services
                    .ResolveLayoutObject(SourceObject(source))
                    .ok_or(NativeHitTestRequiredPort::EmbeddedContent)?,
            )
        } else {
            None
        };
        Ok(Self {
            source,
            root,
            services,
            fragment,
            inline_parent: None,
            text_control,
            embedded_owner,
        })
    }
    fn PaintCursor(&self) -> PaintFragmentCursor<'a> {
        self.fragment
            .as_ref()
            .expect("replaced geometry owner admitted at construction")
            .Cursor()
    }
    pub fn Cursor(&self) -> NativeHitTestCursor<'a> {
        self.source
    }
}

/// A parent cursor is scoped to the source inline adapter. The identity only
/// verifies that the translated method is using that same borrowed scope.
pub struct ResidentInlineParent(::layout::result::InlineCursor);
impl ResidentInlineParent {
    fn Identity(&self) -> usize {
        self as *const _ as usize
    }
}

/// One FragmentItem of the LayoutInline's InlineCursor walk
/// (layout_inline.cc:614-647,671-688), borrowing the native entry.
pub struct ResidentInlineItem<'a> {
    item: NativeHitTestInlineItem<'a>,
    root: PaintFragmentCursor<'a>,
    services: &'a ResidentQueryServices<'a>,
}
impl ResidentInlineItem<'_> {
    pub fn ContainerFragmentIndex(&self) -> usize {
        self.item.ContainerFragmentIndex()
    }
    pub fn HasBoxFragment(&self) -> bool {
        self.item.BoxFragment().is_some()
    }
    pub fn IsOpaqueBoxFragment(&self) -> bool {
        self.item
            .BoxFragment()
            .is_some_and(|fragment| fragment.IsOpaque())
    }
    pub fn OffsetInContainerFragment(&self) -> PhysicalOffset {
        self.item.OffsetInContainerFragment()
    }
    pub fn RectInContainerFragment(&self) -> PhysicalRect {
        self.item.RectInContainerFragment()
    }
    // Calls the corresponding BoxFragmentPainter::NodeAtPoint overload with
    // this very cursor/item/physical-fragment identity and a local context.
    pub fn BoxFragmentNodeAtPoint(
        &self,
        result: &mut HitTestResult<'_, ()>,
        location: &HitTestLocation,
        offset: PhysicalOffset,
        inline_root_offset: PhysicalOffset,
        phase: HitTestPhase,
    ) -> bool {
        let fragment = self
            .item
            .BoxFragment()
            .expect("inline item has a box fragment");
        let fragment =
            ResidentFragment::new(self.root.ForPhysicalFragment(fragment), self.services);
        let container = ResidentFragment::new(
            self.root.ForPhysicalFragment(self.item.Container()),
            self.services,
        );
        let item = ResidentFragmentItem::new(
            self.root
                .ForInlineItem(self.item.Container(), self.item.ItemIndex()),
            self.services,
        );
        let cursor = InlineCursor::ForInlineBox(&container, self.item.ItemIndex());
        BoxFragmentPainter::WithInlineItem(&fragment, cursor, &item).NodeAtPointWithInlineRoot(
            result,
            location,
            offset,
            inline_root_offset,
            phase,
        )
    }
}

// Source: layout_object.h / layout_box.h / layout_inline.h / layout_replaced.h
// / layout_embedded_content.h / layout_text_control.h, the members the
// translated NodeAtPoint bodies read from their LayoutObject.
impl<'a> ResidentNativeHitTestSource<'a> {
    pub fn Kind(&self) -> Kind {
        self.source.Kind()
    }
    pub fn Fragment(&self) -> Option<&ResidentFragment<'a>> {
        self.fragment.as_ref()
    }
    /// LayoutBox::MayIntersect (layout_box_hot.cc:35-68).
    pub fn MayIntersect(
        &self,
        result: &HitTestResult<'_, ()>,
        location: &HitTestLocation,
        offset: PhysicalOffset,
    ) -> bool {
        MayIntersect(self.source, result, location, offset)
    }
    /// The LayoutTextControl subclass (layout_text_control.h); its inner
    /// editor nodes are admitted at construction.
    pub fn TextControl(&self) -> Result<&Self, NativeHitTestRequiredPort> {
        self.text_control
            .as_ref()
            .map(|_| self)
            .ok_or(NativeHitTestRequiredPort::TextControl)
    }
    /// The LayoutEmbeddedContent subclass (layout_embedded_content.h); its
    /// owner node is admitted at construction.
    pub fn Embedded(&self) -> Result<&Self, NativeHitTestRequiredPort> {
        self.embedded_owner
            .as_ref()
            .map(|_| self)
            .ok_or(NativeHitTestRequiredPort::EmbeddedContent)
    }
    /// The native SVG overrides own their extra source state. They receive
    /// the unchanged canonical request/result.
    pub fn SpecialNodeAtPoint(
        &self,
        kind: Kind,
        result: &mut HitTestResult<'_, ()>,
        location: &HitTestLocation,
        offset: PhysicalOffset,
        phase: HitTestPhase,
    ) -> NativeHitTestResult {
        if foundation::WEB_MODULES.svg.is_none() {
            return Ok(false);
        }
        if kind == Kind::SvgRoot {
            return native_hit_test::ReplacedNodeAtPoint(self, result, location, offset, phase);
        }
        debug_assert_eq!(offset, PhysicalOffset::default());
        super::svg_dispatch::NodeAtPoint(
            self.source,
            self.root,
            self.services,
            result,
            location,
            phase,
        )
    }
    pub fn HasSelfPaintingLayer(&self) -> bool {
        self.source.HasSelfPaintingLayer()
    }
    /// LayoutObject::VisibleToHitTestRequest (layout_object.h).
    pub fn VisibleToHitTestRequest(&self, request: &HitTestResultRequest<'_, ()>) -> bool {
        self.source
            .VisibleToHitTestRequest(request.IgnorePointerEventsNone())
    }
    pub fn NeedsLayout(&self) -> bool {
        self.source.NeedsLayout()
    }
    pub fn ChildPaintBlockedByDisplayLock(&self) -> bool {
        self.source.ChildPaintBlockedByDisplayLock()
    }
}

// LayoutInline (layout_inline.cc:597-697,834-844).
impl ResidentNativeHitTestSource<'_> {
    pub fn IsInLayoutNGInlineFormattingContext(&self) -> bool {
        self.source.IsInLayoutNGInlineFormattingContext()
    }
    pub fn CanTraversePhysicalFragments(&self) -> bool {
        self.source.CanTraversePhysicalFragments()
    }
    pub fn IsFragmented(&self) -> bool {
        self.source.IsFragmented()
    }
    pub fn IsDescendantOfParentBlock(&self, parent: &ResidentInlineParent) -> bool {
        let native_parent = self
            .inline_parent
            .expect("culled inline retains its parent cursor");
        assert_eq!(parent.Identity(), native_parent.Identity());
        self.source.IsDescendantOfInlineParent(&native_parent.0)
    }
    pub fn SameLayoutObjectItems(
        &self,
    ) -> Box<dyn Iterator<Item = ResidentInlineItem<'_>> + '_> {
        Box::new(self.source.SameLayoutObjectItems().map(|item| ResidentInlineItem {
            item,
            root: self.root,
            services: self.services,
        }))
    }
    pub fn CulledInlineItems<'s>(
        &'s self,
        parent: &'s ResidentInlineParent,
    ) -> Box<dyn Iterator<Item = ResidentInlineItem<'s>> + 's> {
        let native_parent = self
            .inline_parent
            .expect("culled inline retains its parent cursor");
        assert_eq!(parent.Identity(), native_parent.Identity());
        Box::new(self.source.CulledInlineItems(&native_parent.0).map(|item| {
            ResidentInlineItem {
                item,
                root: self.root,
                services: self.services,
            }
        }))
    }
    pub fn NewRegion(&self) -> crate::core::layout::hit_test_result::HitTestRegion {
        self.services.NewInlineHitTestRegion()
    }
    /// LayoutObject::GetNode(), the real node_.
    pub fn GetNode(&self) -> Option<HitTestNode> {
        self.services.ResolveLayoutObject(SourceObject(self.source))
    }
}

/// Recreate only the source cursor position over the same resident item span.
/// The translated LayoutInline body retains region/target/list semantics.
pub fn HitTestCulledInline(
    root: PaintFragmentCursor<'_>,
    services: &ResidentQueryServices<'_>,
    object: &LayoutObject,
    result: &mut HitTestResult<'_, ()>,
    location: &HitTestLocation,
    offset: PhysicalOffset,
    cursor: InlineCursor<'_>,
) -> NativeHitTestResult {
    let Some(parent_item) = cursor.Current() else {
        return Err(NativeHitTestRequiredPort::Inline);
    };
    let container = match parent_item.Cursor().Cursor() {
        FragmentCursor::Inline { container, .. } => container,
        FragmentCursor::Physical { .. } => return Err(NativeHitTestRequiredPort::Inline),
    };
    let mut parent = ::layout::result::InlineCursor::from_fragment(container);
    if let Some(index) = cursor.parent {
        let items = unsafe { container.Items().as_ref() }
            .expect("culled-inline parent retains FragmentItems");
        parent.MoveToFragmentItem(&items.Items()[index]);
        parent = parent.CursorForDescendants();
    }
    let parent = ResidentInlineParent(parent);
    let mut source =
        ResidentNativeHitTestSource::new(root, NativeHitTestCursor::ForObject(object), services)?;
    source.inline_parent = Some(&parent);
    Ok(layout_inline::HitTestCulledInline(
        &source, result, location, offset, &parent,
    ))
}

// LayoutEmbeddedContent (layout_embedded_content.cc:176-191,205-313).
impl ResidentNativeHitTestSource<'_> {
    pub fn ChildFrameView(&self) -> Result<ChildFrameView<'_>, NativeHitTestRequiredPort> {
        self.services.EmbeddedChildFrameView(
            self.embedded_owner
                .as_ref()
                .expect("embedded content retains its original node owner")
                .node,
        )
    }
    pub fn PointOverResizer(
        &self,
        touch: bool,
        location: &HitTestLocation,
        offset: PhysicalOffset,
    ) -> bool {
        self.source
            .PointOverResizer(*location.Point() - offset, touch)
    }
    pub fn PhysicalContentBoxRect(&self) -> PhysicalRect {
        self.source.PhysicalContentBoxRect()
    }
    pub fn OwnerNode(&self) -> Option<HitTestNode> {
        self.embedded_owner.clone()
    }
}

// LayoutTextControl (layout_text_control.cc:79-93;
// layout_text_control_single_line.cc:39-75;
// layout_text_control_multi_line.cc:31-53).
impl ResidentNativeHitTestSource<'_> {
    pub fn BlockNodeAtPoint(
        &self,
        result: &mut HitTestResult<'_, ()>,
        location: &HitTestLocation,
        offset: PhysicalOffset,
        phase: HitTestPhase,
    ) -> bool {
        // Qualified LayoutBlockFlow::NodeAtPoint uses LayoutBlock's translated
        // MayIntersect and first physical fragment, never virtual redispatch.
        native_hit_test::BlockNodeAtPoint(self, result, location, offset, phase)
    }
    pub fn ControlNode(&self) -> Option<HitTestNode> {
        Some(
            self.text_control
                .as_ref()
                .expect("text control source")
                .control
                .clone(),
        )
    }
    pub fn InnerEditorNode(&self) -> HitTestNode {
        self.text_control
            .as_ref()
            .expect("text control source")
            .editor
            .clone()
    }
    pub fn ContainerNode(&self) -> Option<HitTestNode> {
        self.text_control
            .as_ref()
            .expect("text control source")
            .container
            .clone()
    }
    /// Node::IsDescendantOf(InnerEditorElement()) (node.cc): walk the hit
    /// node's parentNode chain in the live DOM.
    pub fn IsDescendantOfInnerEditor(&self, node: &HitTestNode) -> bool {
        let editor = self
            .text_control
            .as_ref()
            .expect("text control source")
            .editor
            .node;
        node.document
            .Read(node.node, |document, index| {
                let mut parent = document.LiveNodeAt(index).parentNode();
                while let Some(current) = parent {
                    if current.Handle() == editor {
                        return true;
                    }
                    parent = current.parentNode();
                }
                false
            })
            .unwrap_or(false)
    }
    pub fn InnerEditorOffset(&self) -> Option<PhysicalOffset> {
        self.source.InnerEditorOffset()
    }
}

// LayoutReplaced (layout_replaced.cc:129-237; layout_replaced.h:139-146).
impl ResidentNativeHitTestSource<'_> {
    pub fn IsInSelfHitTestingPhase(&self, phase: HitTestPhase) -> bool {
        if self.source.Kind() == Kind::SvgRoot {
            return phase == HitTestPhase::kSelfBlockBackground;
        }
        phase == HitTestPhase::kForeground
            || (phase == HitTestPhase::kSelfBlockBackground
                && self.source.IsReplacedElementRespectingCSSOverflow())
    }
    pub fn HasBorderShape(&self) -> bool {
        self.source.Style().HasBorderShape()
    }
    pub fn HasBorderRadius(&self) -> bool {
        self.source.Style().HasBorderRadius()
    }
    pub fn ShouldClipOverflowAlongEitherAxis(&self) -> bool {
        self.source.ShouldClipOverflowAlongEitherAxis()
    }
    pub fn OverflowClipRect(&self) -> PhysicalRect {
        self.source.OverflowClipRect()
    }
    pub fn ExpandBorderShapeRectForOverflowClipMargin(&self, rect: &mut PhysicalRect) {
        self.source.ExpandBorderShapeRectForOverflowClipMargin(rect)
    }
    pub fn BorderShapeOuterPath(&self, rect: PhysicalRect) -> Box<dyn PathHitTest + '_> {
        self.services.BorderShapeOuterPath(self.PaintCursor(), rect)
    }
    pub fn HitTestOverflowControl(
        &self,
        result: &mut HitTestResult<'_, ()>,
        location: &HitTestLocation,
        offset: PhysicalOffset,
    ) -> bool {
        self.services
            .HitTestOverflowControl(self.PaintCursor(), result, location, offset)
    }
    pub fn IsReplacedElementRespectingCSSOverflow(&self) -> bool {
        self.source.IsReplacedElementRespectingCSSOverflow()
    }
    pub fn StitchedSize(&self) -> PhysicalSize {
        self.source.StitchedSize()
    }
    pub fn BorderBoxRect(&self) -> PhysicalRect {
        self.source.PhysicalBorderBoxRect()
    }
    pub fn VisualOverflowRectIncludingFilters(&self) -> PhysicalRect {
        self.source.VisualOverflowRectIncludingFilters()
    }
    pub fn PixelSnappedBorder(
        &self,
        rect: PhysicalRect,
        inner: bool,
    ) -> Box<ContouredRectHitTest<'_>> {
        self.services
            .ContouredBorder(self.PaintCursor(), rect, inner, false)
    }
    /// LayoutObject::NodeForHitTest() over the real node_.
    pub fn NodeForHitTest(&self) -> Option<HitTestNode> {
        self.services.ResolveNodeForHitTest(SourceObject(self.source))
    }
    // Source layout_replaced.cc:214-237: walk the live LayoutObject siblings,
    // skip self-painting children and add only a LayoutBox's physical location.
    pub fn HitTestChildren(
        &self,
        result: &mut HitTestResult<'_, ()>,
        location: &HitTestLocation,
        offset: PhysicalOffset,
        phase: HitTestPhase,
    ) -> NativeHitTestResult {
        if foundation::WEB_MODULES.svg.is_some() && self.source.Kind() == Kind::SvgRoot {
            return super::svg_dispatch::RootHitTestChildren(
                self.source,
                self.root,
                self.services,
                result,
                location,
                offset,
                phase,
            );
        }
        for child in self.source.ReverseChildren() {
            if child.HasSelfPaintingLayer() {
                continue;
            }
            let child_offset = offset + child.PhysicalLocation().unwrap_or_default();
            if DispatchNativeNodeAtPoint(
                self.root,
                child,
                self.services,
                result,
                location,
                child_offset,
                phase,
            )? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// Recursive virtual dispatch from the live native sibling chain.
pub fn DispatchNativeNodeAtPoint(
    root: PaintFragmentCursor<'_>,
    cursor: NativeHitTestCursor<'_>,
    services: &ResidentQueryServices<'_>,
    result: &mut HitTestResult<'_, ()>,
    location: &HitTestLocation,
    offset: PhysicalOffset,
    phase: HitTestPhase,
) -> NativeHitTestResult {
    let source = ResidentNativeHitTestSource::new(root, cursor, services)?;
    native_hit_test::NodeAtPoint(&source, result, location, offset, phase)
}

/// The LayoutObject a source cursor stands for: NativeHitTestCursor wraps
/// exactly one `&LayoutObject` and its Identity() is that object's address
/// (layout_output/hit_test.rs ForObject / Identity).
fn SourceObject<'a>(source: NativeHitTestCursor<'a>) -> &'a LayoutObject {
    unsafe { &*(source.Identity() as *const LayoutObject) }
}

fn SourceCursor(
    cursor: PaintFragmentCursor<'_>,
) -> Result<NativeHitTestCursor<'_>, NativeHitTestRequiredPort> {
    let object = match cursor.Cursor() {
        FragmentCursor::Physical { fragment, .. } => fragment.GetSelfOrContainerLayoutObject(),
        FragmentCursor::Inline { item, .. } => item.GetLayoutObject(),
    };
    unsafe { object.as_ref() }
        .map(NativeHitTestCursor::ForObject)
        .ok_or(NativeHitTestRequiredPort::MissingLayoutObject)
}

/// LayoutObject::NodeAtPoint's virtual entry using the canonical owner selected
/// by the resident fragment. Errors must be handled as missing integration,
/// never converted to a successful no-hit result.
pub fn LegacyNodeAtPoint(
    cursor: PaintFragmentCursor<'_>,
    services: &ResidentQueryServices<'_>,
    result: &mut HitTestResult<'_, ()>,
    location: &HitTestLocation,
    offset: PhysicalOffset,
    phase: HitTestPhase,
) -> NativeHitTestResult {
    let source = ResidentNativeHitTestSource::new(cursor, SourceCursor(cursor)?, services)?;
    native_hit_test::NodeAtPoint(&source, result, location, offset, phase)
}

/// LayoutObject::HitTestAllPhases, including LayoutBox's MayIntersect gate.
pub fn LegacyHitTestAllPhases(
    cursor: PaintFragmentCursor<'_>,
    services: &ResidentQueryServices<'_>,
    result: &mut HitTestResult<'_, ()>,
    location: &HitTestLocation,
    offset: PhysicalOffset,
) -> NativeHitTestResult {
    let source = ResidentNativeHitTestSource::new(cursor, SourceCursor(cursor)?, services)?;
    native_hit_test::HitTestAllPhases(&source, result, location, offset)
}
