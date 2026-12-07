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
    /// PageAnimator::ScheduleVisualUpdate for this frame.
    pub(crate) fn ScheduleVisualUpdate(&self) {
        if self.IsMainFrame() {
            if let Some(page) = self.Page() {
                page.ScheduleVisualUpdate();
            }
        } else {
            self.MarkNavigationDirty();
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
    /// The Page facts a frame's Document StyleEngine binds.
    pub(super) fn FrameStyleEnvironment(&self) -> FrameStyleEnvironment {
        FrameStyleEnvironment {
            preferred_color_scheme: self.preferred_color_scheme.get(),
            forced_colors: self.forced_colors.get(),
            main_document: self.main.Current(),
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
