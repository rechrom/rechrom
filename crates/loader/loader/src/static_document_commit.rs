//! FrameLoader::CommitNavigation with CommitReason::kJavascriptUrl
//! (frame_loader.cc:1206–1219,1503–1558, document_loader.cc:2743–2786,
//! 3044–3045,3144–3192,3401–3417,3519–3523). The static response has its
//! own loader and arena. The ordinary commit and parser drive the rest.
use super::*;
use crate::document_loader::{
    DocumentLoaderNavigationState, InitialScrollState, StaticDocumentCommit,
    StaticDocumentWindowReuseFacts,
};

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

impl LoaderEngine {
    /// Retire the active load before replacing its navigation aliases.
    pub(crate) fn DetachDocumentLoader(&mut self) {
        // ImageDownloaderImpl::ContextDestroyed cancels this document's clients.
        self.image_downloads = Default::default();
        if let Some(pipeline) = &self.pipeline {
            pipeline.StopModuleLoading();
        }
        self.loader.StopLoading();
        self.lifecycle.SetIsLoading(false);
        self.pipeline.take();
    }

    pub(super) fn CommitJavaScriptURL(
        &mut self,
        source: dom::Node,
        result: &[u16],
        credentialless: bool,
    ) -> io::Result<LoaderEffect> {
        let previous = self
            .current_document
            .as_ref()
            .ok_or_else(|| io::Error::other("missing JavaScript URL source document"))?;
        let (commit, created) = {
            let previous = previous.borrow();
            let old = previous.GetDocument();
            if old.RootHandle() != source || old.IsContextDestroyed() {
                return Err(io::Error::other(
                    "JavaScript URL source document has left the frame",
                ));
            }
            let commit =
                StaticDocumentCommit::ForJavaScriptURL(&self.NavigationState(), old, result);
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
                window_anonymous_matching: self
                    .current_window_credentialless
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
                == crate::document_loader::StaticDocumentWindowDisposition::ReuseInitialWindow
            {
                next.ReuseWindowExecutionContext(old);
            }
            let created = Rc::new(NavigationDocument {
                document: Rc::new(RefCell::new(document)),
                window_choice,
                credentialless,
            });
            (commit, created)
        };
        let url = commit.NavigationState().URL();
        let resources = self.resources.ForDocument(url.clone());
        resources
            .Context()
            .SetReferrerPolicy(self.resources.Context().ReferrerPolicy());
        self.DetachDocumentLoader();
        self.loader
            .ReplaceForStaticCommit(resources.clone(), &commit);
        if let Some(scripting) = self.diagnostic_read_ahead {
            self.loader.EnableDiagnosticReadAhead(scripting);
        }
        self.ResetForDocument(resources);
        self.current_url = url.clone();
        self.lifecycle.SetIsLoading(true);
        commit.SetHistoryItemStateForCommit();

        self.loader.NavigationState().SetCommitted();
        Ok(self.AwaitCommit(
            url,
            LoaderCommitReason::JavaScriptURL(commit),
            Some(created),
        ))
    }
}
