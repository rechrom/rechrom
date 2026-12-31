//! FrameFetchContext's security inputs for one Document's fetcher
//! (core/loader/frame_fetch_context.cc, the fetch client settings object a
//! Document's requests carry: origin, mixed-content settings and the Local
//! Network Access client state). Every frame's Document installs the same
//! pair. HTML and CSS images read the Document's current security context.
//! Fonts read the requesting Document's.
use crate::DocumentResourceFetcher;
use dom::DOM;
use std::{cell::RefCell, rc::Rc};
pub use loader::fetch::{FrameFetchSecurity, FrameFetchSecurityForChildFrame};

/// Install the Document's FrameFetchContext security sources on its fetcher.
pub fn InstallFrameFetchSecurity(resources: &DocumentResourceFetcher, document: Rc<RefCell<DOM>>) {
    resources.SetHTMLImageFetchSecurity(Rc::new(move || {
        FrameFetchSecurity(document.borrow().GetDocument())
    }));
    resources.SetFontFetchSecuritySource(Rc::new(FrameFetchSecurity));
}
