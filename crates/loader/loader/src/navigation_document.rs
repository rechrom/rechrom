//! DocumentLoader::CommitNavigation → InitializeWindow / InstallNewDocument
//! (document_loader.cc). The Loader creates the committed Document and decides
//! whether it reuses the previous Window (ShouldReuseDOMWindow); the host then
//! installs the Document and the selected Window into its Page or Frame.
use document::DocumentEngine;
use document_loader::{
    StaticDocumentWindowChoice, StaticDocumentWindowDisposition, StaticDocumentWindowReuseFacts,
};
use std::rc::Rc;

/// The Document a navigation commits, with its Window decision.
pub struct NavigationDocument {
    pub document: Rc<DocumentEngine>,
    pub window_choice: StaticDocumentWindowChoice,
}

impl NavigationDocument {
    pub fn ReusesInitialWindow(&self) -> bool {
        self.window_choice.Disposition() == StaticDocumentWindowDisposition::ReuseInitialWindow
    }
}

/// Create the next Document for `url` from the frame's current one: a fresh
/// arena with the navigation's security origin and URL, the blob URL registry
/// it inherits, and the Window reuse decision. A reused Window keeps the
/// previous Document's execution context.
pub(crate) fn CreateNavigationDocument(
    previous: &DocumentEngine,
    url: &str,
) -> NavigationDocument {
    let document = Rc::new(DocumentEngine::new());
    {
        let mut owner = document.borrow_mut();
        let next = owner.GetDocumentMut();
        next.InheritBlobURLRegistryFrom(previous.borrow().GetDocument());
        let origin = dom::persistent_document::SecurityOrigin::CreateForNavigation(
            url,
            None,
            Rc::new(dom::persistent_document::SecurityOriginSchemeRegistry::default()),
        );
        next.InitializeSecurityContextForNavigation(origin, false);
        next.SetDocumentURL(url.to_owned());
    }
    let window_choice = StaticDocumentWindowChoice::ForNavigation(
        previous.borrow().GetDocument(),
        document.borrow().GetDocument().SecurityContext().Origin(),
        // The root has no anonymous owner and both actual isolation
        // owners currently use the non-isolated AgentCluster branch.
        (previous
            .borrow()
            .GetDocument()
            .ExecutionContextIsolation()
            .CrossOriginIsolationKeyKnownAbsent()
            && document
                .borrow()
                .GetDocument()
                .ExecutionContextIsolation()
                .CrossOriginIsolationKeyKnownAbsent())
        .then_some(StaticDocumentWindowReuseFacts {
            window_anonymous_matching: true,
            cross_origin_isolation_keys_match: true,
        }),
    );
    let created = NavigationDocument {
        document,
        window_choice,
    };
    if created.ReusesInitialWindow() {
        created
            .document
            .borrow_mut()
            .GetDocumentMut()
            .ReuseWindowExecutionContext(previous.borrow().GetDocument());
    }
    created
}

/// Create a child frame's navigation Document from its parent and the frame
/// owner's policy (sandbox flags, inherited origin and CSP for the request
/// URL). The child's provisional loader binds its fetch context and frame
/// runtime to this Document before the response commits.
pub fn CreateChildFrameDocument(
    parent: &DocumentEngine,
    policy: &dom::frame_owner_loading::FrameOwnerPolicy,
    url: &str,
) -> Rc<DocumentEngine> {
    let document = Rc::new(DocumentEngine::new());
    document
        .borrow_mut()
        .GetDocumentMut()
        .InitializeLocalFrameNavigationDocument(parent.borrow().GetDocument(), policy, url);
    document
}
