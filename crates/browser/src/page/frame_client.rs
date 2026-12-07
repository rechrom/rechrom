//! The one object through which Interaction reaches a frame: it implements
//! every Interaction embedder trait for that frame (grouped by Interaction as
//! FrameViewServices, FrameServices and ChromeClient, after Blink's
//! LocalFrameView, LocalFrame and ChromeClient). The main frame's client
//! follows the frame's current Document; an iframe's client is bound to the
//! Document it was created for and goes inert once that Document is
//! replaced.
use super::local_frame::{FrameTree, LocalFrame};
use super::*;

pub(crate) struct FrameClient {
    pub(crate) frame: Weak<LocalFrame>,
    /// The bound Document for an iframe; None for the main frame, which
    /// follows its current Document.
    pub(crate) document: Option<Weak<FrameDocument>>,
}

#[allow(non_snake_case)]
impl FrameClient {
    /// The client for `frame`: the main frame follows its current Document,
    /// an iframe binds the Document current now.
    pub(crate) fn For(frame: &Rc<LocalFrame>) -> Rc<Self> {
        let document = (!frame.IsMainFrame())
            .then(|| frame.CurrentDocument().map(|document| Rc::downgrade(&document)))
            .flatten();
        Rc::new(Self {
            frame: Rc::downgrade(frame),
            document,
        })
    }
    pub(crate) fn Frame(&self) -> Option<Rc<LocalFrame>> {
        self.frame.upgrade()
    }
    pub(crate) fn Tree(&self) -> Option<Rc<FrameTree>> {
        self.Frame()?.Tree()
    }
    pub(crate) fn Page(&self) -> Option<Rc<PageState>> {
        self.Frame()?.Page()
    }
    pub(crate) fn IsMainFrame(&self) -> bool {
        self.Frame().is_some_and(|frame| frame.IsMainFrame())
    }
    /// The frame's Document this client serves, or None once the bound
    /// iframe Document was replaced or the frame detached.
    pub(crate) fn Document(&self) -> Option<Rc<FrameDocument>> {
        let frame = self.Frame()?;
        let current = frame.CurrentDocument()?;
        match &self.document {
            None => Some(current),
            Some(bound) => {
                let bound = bound.upgrade()?;
                Rc::ptr_eq(&bound, &current).then_some(bound)
            }
        }
    }
}
