//! Read the main document and its resident layout on the document sequence.
//! The embedder supplies element selection and receives only values. Neither
//! the DOM arena nor a layout lease escapes a query.
use super::Page;

#[derive(Clone, Copy)]
pub struct PageNode<'a>(&'a dom::persistent_document::DOMNode);

impl<'a> PageNode<'a> {
    pub fn Id(self) -> u64 {
        self.0.Id()
    }

    pub fn IsHTMLElement(self, name: &str) -> bool {
        self.0.IsHTMLElement(name)
    }

    pub fn Attribute(self, name: &str) -> Option<&'a str> {
        self.0.FindAttribute(name).map(|attr| attr.value.as_str())
    }
}

/// Read-only view of the current frame. No mutable engine handles escape.
pub struct PageQuery<'a>(&'a Page);

impl Page {
    pub fn Query(&self) -> PageQuery<'_> {
        PageQuery(self)
    }
}

impl PageQuery<'_> {
    pub fn DocumentVersion(&self) -> (u128, u64) {
        let owner = self.0.Document();
        let document = owner.GetDocument();
        (document.RootHandle().Identity(), document.DomTreeVersion())
    }

    /// The connected TreeScope index excludes detached panels with the same id.
    pub fn ElementById(&self, id: &str, tag: Option<&str>) -> Option<dom::Element> {
        let owner = self.0.Document();
        let document = owner.GetDocument();
        let index = document.FindElementByIdInTreeScope(document.Root(), id)?;
        if tag.is_some_and(|tag| !document.Node(index).IsHTMLElement(tag)) {
            return None;
        }
        document.ElementHandle(index)
    }

    pub fn Element<T>(
        &self,
        element: dom::Element,
        read: impl FnOnce(PageNode<'_>) -> T,
    ) -> Option<T> {
        let owner = self.0.Document();
        let document = owner.GetDocument();
        Some(read(PageNode(document.Node(element.Index(document)?))))
    }

    pub fn Node<T>(&self, id: u64, read: impl FnOnce(PageNode<'_>) -> T) -> Option<T> {
        let owner = self.0.Document();
        let document = owner.GetDocument();
        Some(read(PageNode(document.Node(document.FindNodeById(id)?))))
    }

    /// Visit from the hit node outwards. Control activation can cross an
    /// internal editor's shadow boundary. Ordinary ancestor styling cannot.
    pub fn FindAncestor<T>(
        &self,
        target: u64,
        cross_shadow: bool,
        mut select: impl FnMut(PageNode<'_>) -> Option<T>,
    ) -> Option<T> {
        let owner = self.0.Document();
        let document = owner.GetDocument();
        let mut index = document.FindNodeById(target)?;
        loop {
            let node = document.Node(index);
            if let Some(value) = select(PageNode(node)) {
                return Some(value);
            }
            index = if cross_shadow {
                document.ParentOrShadowHostElement(index)?
            } else {
                node.Parent()?
            };
        }
    }

    pub fn ControlValue(&self, id: u64) -> Option<String> {
        let owner = self.0.Document();
        let document = owner.GetDocument();
        Some(document.ControlValue(document.FindNodeById(id)?))
    }

    /// Reuse an only Text child so a label update keeps its node identity.
    pub fn TextMutationTarget(&self, id: u64) -> u64 {
        let owner = self.0.Document();
        let document = owner.GetDocument();
        document
            .FindNodeById(id)
            .and_then(|index| match document.Node(index).Children() {
                [only] if document.Node(*only).Type() == dom::DOMNodeType::kText => {
                    Some(document.Node(*only).Id())
                }
                _ => None,
            })
            .unwrap_or(id)
    }

    pub fn FirstClientSize(&self, id: u64) -> Option<(f64, f64)> {
        let _lease = self.0.LeaseLayoutDocument();
        let layout = self.0.GetLayoutEngine();
        let rect = layout
            .Query()
            .Output()?
            .Node(id)?
            .ClientRects()
            .into_iter()
            .next()?;
        Some((rect.width, rect.height))
    }

    pub fn ElementBox(
        &self,
        element: dom::Element,
        scale: f64,
    ) -> Option<(gfx::Size, gfx::RectF, bool)> {
        let _lease = self.0.LeaseLayoutDocument();
        let layout = self.0.GetLayoutEngine();
        let node = layout.Query().Output()?.Node(element.Id())?;
        Some((
            node.PixelSnappedBorderBoxSize()?,
            node.HTMLBoundingClientRectNoLifecycleUpdate(scale as f32),
            node.VisibleToHitTesting(),
        ))
    }

    /// Read all selected boxes under a single lease in the existing hit order.
    pub fn VisitElementBoxes<T>(
        &self,
        scale: f64,
        mut select: impl FnMut(PageNode<'_>) -> Option<T>,
        mut visit: impl FnMut(T, gfx::RectF, bool),
    ) {
        let _lease = self.0.LeaseLayoutDocument();
        let layout = self.0.GetLayoutEngine();
        let Some(output) = layout.Query().Output() else {
            return;
        };
        let owner = self.0.Document();
        let document = owner.GetDocument();
        let mut pending = vec![document.Root()];
        while let Some(index) = pending.pop() {
            let node = document.Node(index);
            pending.extend(node.Children().iter().copied());
            let Some(value) = select(PageNode(node)) else {
                continue;
            };
            let Some(layout) = output.Node(node.Id()) else {
                continue;
            };
            let bounds = layout.HTMLBoundingClientRectNoLifecycleUpdate(scale as f32);
            visit(value, bounds, layout.VisibleToHitTesting());
        }
    }
}
