//! Window-owned pages. Registering a page, displaying it in the trusted
//! browser document and releasing its handle are separate operations.
use crate::{controller::Command, BrowserWindow};
use std::{
    fmt, io,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc,
    },
};

/// Logical page identity. Neither a DOM id nor a compositor surface id.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Hash)]
pub struct PageId(u64);

impl PageId {
    pub(crate) fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }

    pub(crate) fn parse(value: &str) -> Option<Self> {
        value.parse::<u64>().ok().filter(|id| *id != 0).map(Self)
    }

    pub(crate) fn from_document(document: crate::controller::DocumentId) -> Option<Self> {
        (document.0 == MOUNTED).then_some(Self(document.1))
    }

    pub(crate) fn document(self) -> crate::controller::DocumentId {
        (MOUNTED, self.0)
    }
}

impl fmt::Display for PageId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

// Disjoint from tab documents, popups, validation messages and the browser UI.
pub(crate) const MOUNTED: u64 = u64::MAX - 3;
pub(crate) type Action = Arc<dyn Fn(&str) + Send + Sync>;

/// A trusted HTML document using the browser's scripting configuration.
/// Control callbacks run on the browser sequence and must not block.
#[derive(Clone)]
pub struct PageOptions {
    pub(crate) html: String,
    pub(crate) title: String,
    pub(crate) initial_slot: Option<&'static str>,
    pub(crate) action: Action,
    pub(crate) host: Option<Action>,
}

impl PageOptions {
    pub fn new(html: impl Into<String>) -> Self {
        Self {
            html: html.into(),
            title: "Mounted page".into(),
            initial_slot: None,
            action: Arc::new(|_| {}),
            host: None,
        }
    }

    /// Show a tool in the browser UI's shared sidebar as soon as it is mounted.
    /// Its close button and replacement by another tool end the same session.
    pub fn sidebar(
        html: impl Into<String>,
        title: &str,
        close: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let mut options = Self::new(html).with_title(title).on_action(move |action| {
            if action == "close" {
                close();
            }
        });
        options.initial_slot = Some(crate::controller::SIDEBAR);
        options
    }

    /// Name this trusted page in memory reports, including before its first frame.
    pub fn with_title(mut self, title: &str) -> Self {
        let title = title.trim();
        if !title.is_empty() {
            self.title = title.chars().take(100).collect();
        }
        self
    }

    #[cfg(any(feature = "devtools-panel", feature = "memory-panel"))]
    pub fn on_message(mut self, host: impl Fn(&str) + Send + Sync + 'static) -> Self {
        self.host = Some(Arc::new(host));
        self
    }

    pub fn on_action(mut self, action: impl Fn(&str) + Send + Sync + 'static) -> Self {
        self.action = Arc::new(action);
        self
    }
}

#[derive(Clone)]
pub enum Request {
    Mount(PageId, PageOptions),
    Bind(&'static str, Option<PageId>),
    Close(PageId),
    Text(PageId, String, String),
    #[cfg(any(feature = "devtools-panel", feature = "memory-panel"))]
    Message(PageId, String),
}

fn post(sender: &mpsc::Sender<Command>, request: Request) -> io::Result<()> {
    sender
        .send(Command::Page(request))
        .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "window closed"))
}

fn bind(sender: &mpsc::Sender<Command>, element: &str, page: Option<PageId>) -> io::Result<()> {
    let id = crate::controller::MOUNT_POINTS
        .iter()
        .copied()
        .find(|name| *name == element)
        .ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "unknown browser mount point")
        })?;
    post(sender, Request::Bind(id, page))
}

/// Owns a page even while it is detached. Dropping the handle unmounts
/// this page only, including when another page has taken its place.
#[must_use = "dropping the handle unmounts the page"]
pub struct MountedPage {
    id: PageId,
    sender: mpsc::Sender<Command>,
}

impl MountedPage {
    pub(crate) fn create(
        sender: &mpsc::Sender<Command>,
        id: PageId,
        options: PageOptions,
    ) -> io::Result<Self> {
        post(sender, Request::Mount(id, options))?;
        Ok(Self {
            id,
            sender: sender.clone(),
        })
    }

    pub fn id(&self) -> PageId {
        self.id
    }

    /// Set the page attribute on a browser UI web-contents element.
    pub fn show_in(&self, element: &str) -> io::Result<()> {
        bind(&self.sender, element, Some(self.id))
    }

    /// Deliver data only to this mounted document's trusted host bridge.
    #[cfg(feature = "memory-panel")]
    pub fn send_message(&self, message: String) -> io::Result<()> {
        post(&self.sender, Request::Message(self.id, message))
    }

    pub fn set_text(&self, element: &str, value: String) -> io::Result<()> {
        post(&self.sender, Request::Text(self.id, element.into(), value))
    }
}

impl Drop for MountedPage {
    fn drop(&mut self) {
        let _ = post(&self.sender, Request::Close(self.id));
    }
}

impl BrowserWindow {
    /// Register a page without adding a tab. Plain pages start detached.
    pub fn mount(&self, options: PageOptions) -> io::Result<MountedPage> {
        MountedPage::create(self.controller.commands(), PageId::new(), options)
    }

    /// Change the page shown in a browser UI element. None detaches the
    /// current page and preserves its state until its handle is dropped.
    pub fn set_page(&self, element: &str, page: Option<PageId>) -> io::Result<()> {
        bind(self.controller.commands(), element, page)
    }
}
