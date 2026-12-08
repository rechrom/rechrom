//! The frame-facing API (Blink LocalFrame / FrameTree): what frame code asks
//! of its frame, its tree and its Page. Frame code reaches the Page through
//! these methods, not through PageState fields.
use super::local_frame::{FrameTree, LocalFrame};
use super::*;

#[allow(non_snake_case)]
impl LocalFrame {
    /// The frame tree this frame belongs to.
    pub(crate) fn Tree(&self) -> Option<Rc<FrameTree>> {
        self.domain.upgrade()
    }
    /// Frame::IsMainFrame.
    pub(crate) fn IsMainFrame(&self) -> bool {
        self.Tree()
            .is_some_and(|tree| tree.root == self.state.Identity())
    }
    /// Frame::GetPage.
    pub(crate) fn Page(&self) -> Option<Rc<PageState>> {
        self.Tree()?.page.upgrade()
    }
    /// Frame::Parent (None for the main frame).
    pub(crate) fn Parent(&self) -> Option<Rc<LocalFrame>> {
        if self.IsMainFrame() {
            return None;
        }
        self.Tree()?.FrameOrMain(self.parent)
    }
    /// LocalFrame::GetDocument: the frame's current Document.
    pub(crate) fn CurrentDocument(&self) -> Option<Rc<FrameDocument>> {
        self.runtime.borrow().clone()
    }
    /// LocalFrameView::ScheduleAnimation -> PageAnimator::
    /// ScheduleVisualUpdate(frame) (core/frame/local_frame_view.cc,
    /// core/page/page_animator.cc), the same for the main frame and every
    /// iframe: the frame tree records that a local frame needs its
    /// lifecycle, so no retained artifact skips it (LocalFrameView::
    /// UpdateLifecyclePhases runs every non-throttled local frame), and the
    /// local root's Page schedules the animation frame. The Document's
    /// lifecycle state is left as it is.
    pub(crate) fn ScheduleAnimation(&self) -> bool {
        let Some(tree) = self.Tree() else {
            return false;
        };
        tree.dirty.set(true);
        let Some(page) = tree.Page() else {
            return false;
        };
        page.ScheduleVisualUpdate();
        true
    }
    /// Document::ScheduleLayoutTreeUpdate (core/dom/document.cc) for this
    /// frame's Document, then ScheduleAnimation: one request for the main
    /// frame and every iframe. The Document rewinds its lifecycle to
    /// kVisualUpdatePending.
    pub(crate) fn ScheduleVisualUpdate(&self) {
        if !self.ScheduleAnimation() {
            return;
        }
        if let Some(doc) = self.CurrentDocument() {
            // An owner that reports while it still holds its Document (a
            // focus-state or parser receiver) already scheduled that
            // Document's update; never re-borrow it here.
            if let Ok(owner) = doc.document.Handle().try_borrow() {
                owner.GetDocument().Lifecycle().ScheduleVisualUpdate();
            }
        }
    }
}

/// The Page the Frame tree belongs to. Both live for the Page's lifetime;
/// a main-frame navigation replaces only the main frame's Document
/// (PageState::InstallPreparedMainDocument).
#[derive(Clone)]
pub(super) struct LocalFramePageOwner(Weak<PageState>);
impl LocalFramePageOwner {
    pub(super) fn new(page: Weak<PageState>) -> Self {
        Self(page)
    }
    pub(super) fn upgrade(&self) -> Option<Rc<PageState>> {
        self.0.upgrade()
    }
    pub(super) fn Downgrade(&self) -> Weak<PageState> {
        self.0.clone()
    }
}

/// The Page-wide facts a frame's Document StyleEngine binds: the Page's
/// media preferences and the main Document's CSSFontSelector (Blink reads
/// them through Frame::GetPage / Page::MainFrame).
pub(super) struct FrameStyleEnvironment {
    pub(super) preferred_color_scheme: PreferredColorScheme,
    pub(super) forced_colors: ForcedColors,
    /// The main frame's current Document, whose CSSFontSelector every
    /// child Document shares.
    pub(super) main_document: Rc<FrameDocument>,
}

#[allow(non_snake_case)]
impl PageState {
    /// The Page's frame tree (Page::MainFrame and its descendants).
    pub(super) fn FrameTree(&self) -> &Rc<FrameTree> {
        &self.local_frames
    }
    /// Page::MainFrame()->GetDocument(): the main frame's current Document.
    /// The main frame always has one once the Page is constructed
    /// (InstallMainDocument); a commit swaps it in place
    /// (InstallPreparedMainDocument).
    pub(crate) fn MainDocument(&self) -> Rc<FrameDocument> {
        self.local_frames
            .main_frame
            .CurrentDocument()
            .expect("the main frame has a current Document")
    }
    /// Whether `document` is the main frame's current Document.
    pub(crate) fn IsMainDocument(&self, document: &FrameDocument) -> bool {
        self.local_frames
            .main_frame
            .runtime
            .borrow()
            .as_ref()
            .is_some_and(|current| std::ptr::eq(Rc::as_ptr(current), document))
    }
    /// The Page facts a frame's Document StyleEngine binds.
    pub(super) fn FrameStyleEnvironment(&self) -> FrameStyleEnvironment {
        FrameStyleEnvironment {
            preferred_color_scheme: self.preferred_color_scheme.get(),
            forced_colors: self.forced_colors.get(),
            main_document: self.MainDocument(),
        }
    }
}

#[allow(non_snake_case)]
impl FrameTree {
    /// Frame::GetPage for every frame of the tree.
    pub(crate) fn Page(&self) -> Option<Rc<PageState>> {
        self.page.upgrade()
    }
    /// The frame with identity `token`, the main frame included.
    pub(crate) fn FrameOrMain(&self, token: u64) -> Option<Rc<LocalFrame>> {
        if token == self.root {
            return Some(self.main_frame.clone());
        }
        self.Frame(token)
    }
}

/// One frame and the Document a frame-scoped owner was bound for (Blink: the
/// LocalFrame and Document a LocalFrameView, ScrollableArea or
/// LocalDOMWindow belongs to). The same value serves the main frame and an
/// iframe; the main frame's Document is the Page's local root Document, so
/// it is current while it is the Page's main Document.
#[derive(Clone)]
pub(super) struct FrameDocumentRef {
    pub(crate) frame: Weak<LocalFrame>,
    pub(crate) document: Weak<FrameDocument>,
}

#[allow(non_snake_case)]
impl FrameDocumentRef {
    /// `frame` bound to `document`.
    pub(crate) fn new(frame: &Rc<LocalFrame>, document: &Rc<FrameDocument>) -> Self {
        Self {
            frame: Rc::downgrade(frame),
            document: Rc::downgrade(document),
        }
    }
    /// The Page's main frame bound to the Page's current main Document.
    pub(crate) fn Main(page: &PageState) -> Self {
        Self {
            frame: Rc::downgrade(&page.FrameTree().main_frame),
            document: Rc::downgrade(&page.MainDocument()),
        }
    }
    /// The main frame of the Page behind `page`, bound to its current main
    /// Document; dangling once the Page is gone.
    pub(crate) fn MainFromWeak(page: &Weak<PageState>) -> Self {
        match page.upgrade() {
            Some(page) => Self::Main(&page),
            None => Self {
                frame: Weak::new(),
                document: Weak::new(),
            },
        }
    }
    pub(crate) fn Frame(&self) -> Option<Rc<LocalFrame>> {
        self.frame.upgrade()
    }
    /// Frame::IsMainFrame of the live frame.
    pub(crate) fn IsMainFrame(&self) -> bool {
        self.Frame().is_some_and(|frame| frame.IsMainFrame())
    }
    /// The Page, while this is the main frame and its bound Document is
    /// still the Page's main Document (the local root's Page-level owners).
    pub(crate) fn MainDocumentPage(&self) -> Option<Rc<PageState>> {
        let frame = self.Frame().filter(|frame| frame.IsMainFrame())?;
        let page = frame.Page()?;
        let document = self.document.upgrade()?;
        page.IsMainDocument(&document).then_some(page)
    }
    /// The frame and its bound Document while that Document is the frame's
    /// current one. The main frame's current Document is the Page's main
    /// Document (the Page owns the local root's Document); an iframe's is
    /// its LocalFrame's current runtime.
    pub(crate) fn CurrentOwners(&self) -> Option<(Rc<LocalFrame>, Rc<FrameDocument>)> {
        let frame = self.Frame()?;
        let document = self.document.upgrade()?;
        let current = if frame.IsMainFrame() {
            frame.Page().is_some_and(|page| page.IsMainDocument(&document))
        } else {
            frame.IsCurrentRuntime(&document)
        };
        current.then_some((frame, document))
    }
}
