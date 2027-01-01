//! Borrowed physical walk over the published result. Keep LayoutNG's child
//! links and inline item order (box_fragment_painter.cc PaintBlockChildren /
//! PaintInlineItems, pre_paint_tree_walk.cc:1543-1582 WalkChildren).
use super::layout_fragment_fragment_cursor_children::{
    paint_fragment_children, PaintFragmentChildren,
};
use super::PaintFragmentCursor;
use crate::fragment_tree::{FragmentKind, FragmentPaintData};

/// An occurrence in one paint result. No access to the underlying object,
/// mutation methods or lease. Child walks reuse the existing source cursor.
#[derive(Clone, Copy)]
pub struct PaintFragmentView<'a>(PaintFragmentCursor<'a>);

impl<'a> PaintFragmentCursor<'a> {
    pub fn AsView(self) -> PaintFragmentView<'a> {
        PaintFragmentView(self)
    }
}

impl FragmentPaintData {
    /// Retained paint distinguishes multiple occurrences of the same node.
    pub fn PaintIdentity(&self) -> (u64, u64, u64, u32) {
        (
            self.ViewNodeId(),
            self.ViewFragmentInstanceId(),
            self.paint.DisplayItemClientId(),
            self.ViewDisplayItemFragment(),
        )
    }
}

impl<'a> PaintFragmentView<'a> {
    #[inline]
    pub fn Id(self) -> super::FragmentId<'a> {
        self.0.FragmentId()
    }

    /// Direct children in source order. No sibling list is built.
    #[inline]
    pub fn GetChildren(self) -> FragmentChildren<'a> {
        FragmentChildren(paint_fragment_children(self.0))
    }

    #[inline]
    pub fn ChildIds(self) -> impl Iterator<Item = super::FragmentId<'a>> {
        self.GetChildren().map(Self::Id)
    }

    /// Depth-first preorder including this occurrence.
    pub fn Iter(self) -> FragmentWalk<'a> {
        FragmentWalk {
            pending: Some(self),
            parent: None,
            stack: Vec::new(),
        }
    }

    pub fn Descendants(self) -> FragmentWalk<'a> {
        FragmentWalk {
            pending: None,
            parent: Some(self),
            stack: Vec::new(),
        }
    }

    pub fn Size(self) -> foundation::PhysicalSize {
        self.0.Cursor().Size()
    }

    pub fn Offset(self) -> foundation::PhysicalOffset {
        self.0.Cursor().Offset()
    }

    pub fn IsLayoutReplaced(self) -> bool {
        self.0.IsLayoutReplaced()
    }

    pub fn ReplacedSize(self) -> Option<(f64, f64)> {
        let size = self.0.ViewReplacedContent()?.size;
        Some((size.width, size.height))
    }

    pub fn ContentWidth(self) -> f64 {
        self.0.ViewContentSize().width
    }

    pub fn EffectiveZoom(self) -> f32 {
        self.0.paint.EffectiveZoom()
    }

    pub fn ImageResourceId(self) -> Option<u64> {
        self.0.DocumentStyleResources().image_resource_id
    }

    pub fn EmbeddingColorScheme(self) -> Option<u8> {
        let style = self.0.Style();
        (!style.ColorSchemeFlagsIsNormal()).then(|| {
            u8::from(matches!(
                style.UsedColorScheme(),
                layout_style::style::color_scheme::mojom::blink::ColorScheme::kDark
            ))
        })
    }

    pub fn Identity(self) -> (u64, u64, u64, u32) {
        self.0.PaintData().PaintIdentity()
    }

    #[inline]
    pub fn Kind(self) -> FragmentKind {
        self.0.ViewKind()
    }

    #[inline]
    pub fn NodeId(self) -> u64 {
        self.0.ViewNodeId()
    }

    #[inline]
    pub fn LogicalTreeOrder(self) -> u64 {
        self.0.paint.LogicalTreeOrder()
    }

    pub fn IsSVGHiddenContainer(self) -> bool {
        self.0.paint.IsSVGHiddenContainer()
    }
}

/// Physical links, inline occurrences and SVG children have different
/// storage. The underlying cursor selects the appropriate iterator.
pub struct FragmentChildren<'a>(PaintFragmentChildren<'a>);

impl<'a> Iterator for FragmentChildren<'a> {
    type Item = PaintFragmentView<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(PaintFragmentView)
    }
}

impl std::iter::FusedIterator for FragmentChildren<'_> {}

/// One iterator per active ancestor. Descending is deferred until the
/// following next() so breaking or pruning never opens an unwanted subtree.
pub struct FragmentWalk<'a> {
    pending: Option<PaintFragmentView<'a>>,
    parent: Option<PaintFragmentView<'a>>,
    stack: Vec<FragmentChildren<'a>>,
}

impl FragmentWalk<'_> {
    pub fn SkipChildren(&mut self) {
        self.parent = None;
    }

    pub fn Depth(&self) -> usize {
        self.stack.len()
    }
}

impl<'a> Iterator for FragmentWalk<'a> {
    type Item = PaintFragmentView<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if let Some(root) = self.pending.take() {
            self.parent = Some(root);
            return Some(root);
        }
        if let Some(parent) = self.parent.take() {
            self.stack.push(parent.GetChildren());
        }
        loop {
            if let Some(child) = self.stack.last_mut()?.next() {
                self.parent = Some(child);
                return Some(child);
            }
            self.stack.pop();
        }
    }
}

impl std::iter::FusedIterator for FragmentWalk<'_> {}
