//! DocumentLoader::CommitNavigation → InitializeWindow / InstallNewDocument
//! (document_loader.cc). The Loader creates the committed Document and decides
//! whether it reuses the previous Window (ShouldReuseDOMWindow); the host then
//! installs the Document and the selected Window into its Page or Frame.
//!
//! The Document crosses as its shared `Rc<RefCell<DOM>>` owner (boundary 1);
//! the host wraps that same owner in its document engine.
use document_state::{
    DocumentLoaderNavigationState, StaticDocumentCommit, StaticDocumentWindowChoice,
    StaticDocumentWindowReuseFacts,
};
use dom::persistent_document::PersistentDocument;
use dom::DOM;
use loader_contracts::{ChildFrameOwner, NavigationDocument};
use std::{cell::RefCell, io, rc::Rc};

/// HTMLIFrameElement's `credentialless` attribute (html_iframe_element.cc
/// ParseAttribute → credentialless_), read from the parent Document when the
/// child's Window is chosen.
pub fn FrameCredentialless(parent: &PersistentDocument, owner: dom::Node) -> bool {
    parent
        .FindNodeById(owner.Id())
        .is_some_and(|node| parent.Node(node).FindAttribute("credentialless").is_some())
}

/// The child branch's inputs to `CreateNavigationDocument`: the parent
/// Document, the owner facts, and the credentialless state of the Window
/// being replaced (`None` before the frame's first commit: its initial empty
/// Document was created for the owner's state at that time).
pub struct ChildNavigationDocumentInputs<'a> {
    pub parent: &'a DOM,
    pub owner: &'a ChildFrameOwner,
    pub previous_credentialless: Option<bool>,
}

/// Create the next Document for `url` from the frame's current one
/// (document_loader.cc CommitNavigation → InitializeWindow /
/// InstallNewDocument). The outermost frame gets a fresh arena with the
/// navigation's security origin and URL, the blob URL registry it inherits,
/// and the Window reuse decision; a reused Window keeps the previous
/// Document's execution context. A child frame (`child`) gets a Document
/// initialized from its parent and owner policy, with the Window decision
/// over its own facts.
pub fn CreateNavigationDocument(
    previous: &DOM,
    child: Option<ChildNavigationDocumentInputs<'_>>,
    url: &str,
) -> NavigationDocument {
    if let Some(child) = child {
        return CreateChildNavigationDocument(previous, child, url);
    }
    let document = Rc::new(RefCell::new(previous.NewNavigationDocument()));
    {
        let mut owner = document.borrow_mut();
        let next = owner.GetDocumentMut();
        next.InheritBlobURLRegistryFrom(previous.GetDocument());
        let origin = dom::persistent_document::SecurityOrigin::CreateForNavigation(
            url,
            None,
            Rc::new(dom::persistent_document::SecurityOriginSchemeRegistry::default()),
        );
        next.InitializeSecurityContextForNavigation(origin, false);
        next.SetDocumentURL(url.to_owned());
    }
    let window_choice = StaticDocumentWindowChoice::ForNavigation(
        previous.GetDocument(),
        document.borrow().GetDocument().SecurityContext().Origin(),
        // The root has no anonymous owner and both actual isolation
        // owners currently use the non-isolated AgentCluster branch.
        (previous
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
        credentialless: false,
    };
    if created.ReusesInitialWindow() {
        created
            .document
            .borrow_mut()
            .GetDocumentMut()
            .ReuseWindowExecutionContext(previous.GetDocument());
    }
    created
}

/// The child branch of `CreateNavigationDocument`, with
/// DocumentLoader::ShouldReuseDOMWindow (document_loader.cc:2663-2707) over a
/// child frame's facts: the replaced Document is the initial empty one, its
/// origin can access the new one, the credentialless state matches and the
/// cross-origin isolated capability matches. The child keeps today's
/// execution-context ownership: the Window owner decides what a reused Window
/// keeps.
fn CreateChildNavigationDocument(
    previous: &DOM,
    child: ChildNavigationDocumentInputs<'_>,
    url: &str,
) -> NavigationDocument {
    let document = CreateChildFrameDocument(child.parent, &child.owner.policy, url);
    let credentialless = FrameCredentialless(child.parent.GetDocument(), child.owner.owner);
    let window_choice = {
        let next = document.borrow();
        let next = next.GetDocument();
        let old = previous.GetDocument();
        StaticDocumentWindowChoice::ForNavigation(
            old,
            next.SecurityContext().Origin(),
            Some(StaticDocumentWindowReuseFacts {
                window_anonymous_matching: child.previous_credentialless.unwrap_or(credentialless)
                    == credentialless,
                cross_origin_isolation_keys_match: old
                    .ExecutionContextIsolation()
                    .CrossOriginIsolatedCapability()
                    == next
                        .ExecutionContextIsolation()
                        .CrossOriginIsolatedCapability(),
            }),
        )
    };
    NavigationDocument {
        document,
        window_choice,
        credentialless,
    }
}

/// Create a child frame's navigation Document from its parent and the frame
/// owner's policy (sandbox flags, inherited origin and CSP for the request
/// URL). The child's provisional loader binds its fetch context and frame
/// runtime to this Document before the response commits.
pub fn CreateChildFrameDocument(
    parent: &DOM,
    policy: &dom::frame_owner_loading::FrameOwnerPolicy,
    url: &str,
) -> Rc<RefCell<DOM>> {
    let document = Rc::new(RefCell::new(parent.NewNavigationDocument()));
    document
        .borrow_mut()
        .GetDocumentMut()
        .InitializeLocalFrameNavigationDocument(parent.GetDocument(), policy, url);
    document
}

/// FrameLoader::CommitNavigation with CommitReason::kJavascriptUrl
/// (frame_loader.cc:1206–1219,1503–1558, document_loader.cc:2743–2786,
/// 3044–3045,3144–3192,3401–3417,3519–3523). Resolve security and Window
/// reuse against the old document before the engine retires its loader.
pub(super) fn CreateJavaScriptURLDocument(
    previous: &DOM,
    navigation: &Rc<DocumentLoaderNavigationState>,
    source: dom::Node,
    result: &[u16],
    previous_credentialless: Option<bool>,
    credentialless: bool,
) -> io::Result<(Rc<StaticDocumentCommit>, Rc<NavigationDocument>)> {
    let old = previous.GetDocument();
    if old.RootHandle() != source || old.IsContextDestroyed() {
        return Err(io::Error::other(
            "JavaScript URL source document has left the frame",
        ));
    }
    let commit = StaticDocumentCommit::ForJavaScriptURL(navigation, old, result);
    let mut document = previous.NewNavigationDocument();
    let next = document.GetDocumentMut();
    next.InheritBlobURLRegistryFrom(old);
    // Install the inherited CSP and origin before any resource client
    // can capture them, including the Window's bindings.
    commit.PrepareDocumentSecurity(next);
    next.InheritNavigationBaseURLFrom(old);
    next.SetScriptingEnabled(old.ScriptingEnabled());
    next.SetRequiredDocumentPolicy(old.RequiredDocumentPolicy());
    let facts = StaticDocumentWindowReuseFacts {
        // InitializeWindow takes the old PolicyContainer unchanged.
        window_anonymous_matching: previous_credentialless
            .is_none_or(|current| current == credentialless),
        cross_origin_isolation_keys_match: old
            .ExecutionContextIsolation()
            .CrossOriginIsolatedCapability()
            == next
                .ExecutionContextIsolation()
                .CrossOriginIsolatedCapability(),
    };
    let window_choice = commit
        .WindowDisposition(Some(facts))
        .ok_or_else(|| io::Error::other("missing static Window reuse facts"))?;
    if window_choice.Disposition()
        == document_state::StaticDocumentWindowDisposition::ReuseInitialWindow
    {
        next.ReuseWindowExecutionContext(old);
    }
    let created = Rc::new(NavigationDocument {
        document: Rc::new(RefCell::new(document)),
        window_choice,
        credentialless,
    });
    Ok((commit, created))
}
