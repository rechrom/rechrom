//! The LayoutBox AutoscrollController drives ([`AutoscrollBox`]): the
//! resident LayoutObject of a frame, entered through the frame's FrameHost
//! for each geometry read or scroll, as Blink's AutoscrollController holds
//! the LayoutBox itself (autoscroll_controller.cc) and LayoutBox runs
//! FindAutoscrollable, CalculateAutoscrollDirection and Autoscroll
//! (layout_box.cc). Root-frame mapping is LocalFrameView::ConvertToRootFrame
//! / ConvertFromRootFrame of the object's frame view; a scroll result goes
//! back through FrameHost::DidScroll.
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! third_party/blink/renderer/core/page/autoscroll_controller.cc,
//! core/layout/layout_box.cc (FindAutoscrollable, Autoscroll,
//! CalculateAutoscrollDirection, CanAutoscroll), core/layout/
//! layout_object.cc:4086-4091 (GetFrame), core/html/forms/
//! html_select_element.cc:1371-1373 (AutoscrollBox).
use std::rc::Rc;

use interaction_autoscroll::AutoscrollLayout;
use interaction_hit_testing::frame::{FrameHostBinding, FrameView};
use interaction_input::public::common::input::web_pointer_properties::PointF;
use layout::queries::{NativeAutoscrollLayout, NativeAutoscrollSource};

/// A LayoutObject of `frame` that AutoscrollController holds.
pub struct AutoscrollBox {
    binding: FrameHostBinding,
    native: NativeAutoscrollLayout,
}

impl AutoscrollBox {
    /// Node::GetLayoutObject of `node` in `frame`'s Document; None without
    /// a resident LayoutObject.
    pub fn ForNode(binding: FrameHostBinding, node: u64) -> Option<Rc<dyn AutoscrollLayout>> {
        let native = binding
            .ReadView(|view| view.layout.Scroll().AutoscrollLayoutFor(node))
            .ok()
            .flatten()?;
        Some(Rc::new(Self { binding, native }))
    }
    fn Wrap(&self, native: NativeAutoscrollLayout) -> Rc<dyn AutoscrollLayout> {
        Rc::new(Self {
            binding: self.binding.clone(),
            native,
        })
    }
    fn Read<T>(&self, read: impl FnOnce(&FrameView<'_>) -> T) -> Option<T> {
        self.binding.ReadView(read).ok()
    }
    /// The LayoutObject entered for one call in its frame's Layout.
    ///
    /// The source works in the frame's absolute coordinates, which already
    /// subtract the LayoutView's scroll offset (LayoutObject::
    /// OffsetFromScrollableContainer, as Blink's LocalToAbsolute does), so
    /// no further document translation applies: the root-frame mapping is
    /// only LocalFrameView::ConvertToRootFrame / ConvertFromRootFrame
    /// (layout_box.cc:1563-1584,1611-1619), done by the FrameView below.
    fn Query<T>(&self, query: impl FnOnce(&NativeAutoscrollSource<'_>) -> T) -> Option<T> {
        let native = &self.native;
        self.binding
            .MutateLayout(|engine| {
                let frame = layout::values::NativeScrollFrameGeometry::default();
                let source = engine.ScrollMut().NativeAutoscrollSource(native, frame)?;
                Some(query(&source))
            })
            .flatten()
    }
    /// LocalFrame::DeprecatedLocalOwner's LayoutObject in the parent frame
    /// (none for the main frame).
    fn OwnerLayoutInParentFrame(&self) -> Option<Rc<dyn AutoscrollLayout>> {
        let parent = self.binding.host.Parent(self.binding.frame)?;
        let owner = self.binding.host.OwnerElement(self.binding.frame)?;
        Self::ForNode(
            FrameHostBinding {
                frame: parent,
                host: self.binding.host.clone(),
            },
            owner.Id(),
        )
    }
}

impl AutoscrollLayout for AutoscrollBox {
    fn Identity(&self) -> usize {
        self.native.Identity()
    }
    // LayoutObject::GetFrame(): the frame of the object's Document, read
    // without entering Layout, because StopAutoscrollIfNeeded asks it from
    // inside the destroying Layout mutation (layout_object.cc:4086-4091).
    fn FrameIdentity(&self) -> Option<usize> {
        self.binding
            .host
            .Generation(self.binding.frame)
            .map(|_| self.binding.frame as usize)
    }
    fn HasPage(&self) -> bool {
        self.Read(|view| view.dom.GetDocument().IsActive())
            .unwrap_or(false)
    }
    fn IsBox(&self) -> bool {
        self.Query(|s| s.IsBox()).unwrap_or(false)
    }
    fn HasNode(&self) -> bool {
        self.Query(|s| s.NodeId().is_some()).unwrap_or(false)
    }
    fn NodeId(&self) -> Option<u64> {
        self.Query(|s| s.NodeId()).flatten()
    }
    // GetFrame()->IsAttached() && IsOutermostMainFrame()
    // (autoscroll_controller.cc:523-535).
    fn IsAttachedOutermostMainFrame(&self) -> bool {
        self.binding.host.Generation(self.binding.frame).is_some()
            && self.binding.host.Root() == self.binding.frame
    }
    fn FindAutoscrollable(&self, middle: bool) -> Option<Rc<dyn AutoscrollLayout>> {
        use layout::values::NativeAutoscrollSearch;
        match self.Query(|source| source.FindAutoscrollableInFrame(middle))? {
            NativeAutoscrollSearch::Found(layout) => Some(self.Wrap(layout)),
            NativeAutoscrollSearch::ParentFrame => {
                self.OwnerLayoutInParentFrame()?.FindAutoscrollable(middle)
            }
            NativeAutoscrollSearch::NotFound => None,
        }
    }
    fn NodeAutoscrollBox(&self) -> Option<Rc<dyn AutoscrollLayout>> {
        let node = self.Query(|s| s.NodeId())??;
        // Node's default is null; HTMLSelectElement.cc:1371-1373 is the only
        // desktop override, returning its own box only for listbox selects.
        let listbox = self
            .Read(|view| {
                let d = view.dom.GetDocument();
                let i = d.FindNodeById(node)?;
                Some(d.Node(i).IsHTMLElement("select") && !d.SelectUsesMenuList(i))
            })
            .flatten()
            .unwrap_or(false);
        if !listbox {
            return None;
        }
        self.Query(|s| s.IsBox())
            .unwrap_or(false)
            .then(|| self.Wrap(self.native.clone()))
    }
    fn StopNodeAutoscroll(&self) {
        // Ordinary Node::StopAutoscroll is empty. Select's source release is
        // executed by the call-scoped interaction transaction.
    }
    fn CalculateAutoscrollDirection(&self, p: PointF) -> (f64, f64) {
        // LayoutBox::CalculateAutoscrollDirection (layout_box.cc:1611-1619):
        // the absolute scrolling box (AbsoluteBoundingBoxRect, scroll offsets
        // of its scroll containers already applied) maps into the root frame
        // through LocalFrameView::ConvertToRootFrame only.
        let Some(rect) = self.Query(|source| source.ScrollingBoxRect()).flatten() else {
            return (0.0, 0.0);
        };
        let Some(rect) = self.Read(|view| view.ConvertToRootFrameRect(rect)) else {
            return (0.0, 0.0);
        };
        self.Query(|source| {
            source.CalculateAutoscrollDirectionForRootRect((p.x() as f64, p.y() as f64), rect)
        })
        .unwrap_or_default()
    }
    fn Autoscroll(&self, p: (f64, f64)) -> bool {
        // LocalFrameView::ConvertFromRootFrame of the object's frame.
        let Some(p) = self
            .Read(|view| view.ConvertFromRootFrame(gfx::PointF::new(p.0 as f32, p.1 as f32)))
            .flatten()
        else {
            return false;
        };
        let Some(result) = self.Query(|s| s.Autoscroll((p.x() as f64, p.y() as f64))) else {
            return false;
        };
        let did_scroll = result.did_scroll;
        self.binding.DidScroll(result);
        did_scroll
    }
    fn ParentCrossingDocumentBoundary(&self) -> Option<Rc<dyn AutoscrollLayout>> {
        if let Some(parent) = self.Query(|s| s.Parent())? {
            return Some(self.Wrap(parent));
        }
        self.OwnerLayoutInParentFrame()
    }
    fn HasScrollableOverflow(&self, horizontal: bool) -> bool {
        self.Query(|s| s.HasScrollableOverflow(horizontal))
            .unwrap_or(false)
    }
    fn CanPropagate(&self, horizontal: bool) -> bool {
        self.Query(|s| {
            let (x, y, bx, by) = s.PropagationFacts();
            if horizontal {
                !x || bx == style_values::style_constants::EOverscrollBehavior::kAuto
            } else {
                !y || by == style_values::style_constants::EOverscrollBehavior::kAuto
            }
        })
        .unwrap_or(false)
    }
    fn IsUserScrollable(&self) -> bool {
        self.Query(|s| s.IsUserScrollable()).unwrap_or(false)
    }
}
