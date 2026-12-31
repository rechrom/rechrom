//! The document and owner identities crossing a navigation commit.
//! DocumentLoader::CommitNavigation (document_loader.cc:3044-3045).
use crate::LoaderDocumentLifecycleState;
use dom::{frame_owner_loading::FrameOwnerPolicy, DOM};
use loader_document_base::{
    DocumentLoaderNavigationState, InitialScrollState, StaticDocumentCommit,
    StaticDocumentWindowChoice, StaticDocumentWindowDisposition,
};
use std::{cell::RefCell, rc::{Rc, Weak}};

/// The Document a navigation commits, with its Window decision.
pub struct NavigationDocument {
    pub document: Rc<RefCell<DOM>>,
    pub window_choice: StaticDocumentWindowChoice,
    /// The committed Window's credentialless state (the owner's
    /// `credentialless` attribute at commit; always false for the outermost
    /// frame). DocumentLoader::ShouldReuseDOMWindow compares it
    /// (`window_anonymous_matching`).
    pub credentialless: bool,
}

impl NavigationDocument {
    pub fn ReusesInitialWindow(&self) -> bool {
        self.window_choice.Disposition() == StaticDocumentWindowDisposition::ReuseInitialWindow
    }
}

/// A child frame's owner facts its FrameLoader reads at commit
/// (frame_loader.cc: `frame_->Owner()`'s policy and `frame_->Tree().Parent()`'s
/// Document, which the child's security context inherits from).
#[derive(Clone)]
pub struct ChildFrameOwner {
    /// The frame owner element in the parent Document.
    pub owner: dom::Node,
    /// The owner's sandbox, container and required document policy.
    pub policy: FrameOwnerPolicy,
    /// The parent frame's current Document.
    pub parent: Weak<RefCell<DOM>>,
}

/// Publish these aliases as one owner snapshot. Retained aliases to the old
/// DocumentLoader continue to name the original navigation/lifetime.
#[derive(Clone)]
pub struct LoaderDocumentOwners {
    pub navigation: Rc<DocumentLoaderNavigationState>,
    pub initial_scroll: Rc<InitialScrollState>,
    pub lifecycle: Rc<LoaderDocumentLifecycleState>,
}
/// The reason determines how the frame publishes navigation state.
/// A JavaScript URL clones the old navigation and retains its document token.
#[derive(Clone)]
pub enum LoaderCommitReason {
    Navigation,
    Supplied,
    JavaScriptURL(Rc<StaticDocumentCommit>),
}

impl LoaderCommitReason {
    pub fn IsReplacement(&self) -> bool {
        matches!(self, Self::JavaScriptURL(_))
    }
}
