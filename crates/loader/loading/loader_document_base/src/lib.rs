//! The navigation shared by the frame, loading engine and document loader.
//! History, commit policy, load timing and initial scroll state keep their
//! identity across callbacks and are replaced together on navigation.
#![allow(non_snake_case, non_camel_case_types)]

mod assembly;
pub mod document_load_timing;
mod navigation;
mod referrer;

pub use assembly::{DocumentParserDriver, IDocumentLoaderEngine};
pub use document_load_timing::DocumentLoadTiming;
pub use navigation::{
    DocumentLoaderNavigationState, HistoryCommitType, SameDocumentCommit,
    SameDocumentCommitNotification, SameDocumentCommitStage, SameDocumentNavigationFacts,
    SameDocumentNavigationParams, SameDocumentNavigationType, StaticDocumentCommit,
    StaticDocumentWindowChoice, StaticDocumentWindowDisposition, StaticDocumentWindowReuseFacts,
    UserNavigationInvolvement,
};
pub use referrer::{HistoryReferrerPolicy, LoaderReferrerPolicy};

use html_parser::html_parser::HTMLParserResult;

/// Original DocumentLoader::InitialScrollState (document_loader.h:337-345).
/// Page retains only an alias to this loader-owned state for synchronous edits.
#[derive(Default)]
pub struct InitialScrollState {
    pub was_scrolled_by_user: std::cell::Cell<bool>,
    pub did_restore_from_history: std::cell::Cell<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocumentLoaderStatus {
    kIdle,
    kLoading,
    kResponseReady,
    kParsing,
    kFinished,
    kFailed,
    kCancelled,
}
#[derive(Clone, Copy, Debug)]
pub struct DocumentLoadBudget {
    pub body_bytes: usize,
    pub parser_tokens: usize,
}
impl Default for DocumentLoadBudget {
    fn default() -> Self {
        Self {
            body_bytes: 16 * 1024,
            parser_tokens: 4096,
        }
    }
}
// The existing standalone parser adapters specify a token budget only.
impl From<usize> for DocumentLoadBudget {
    fn from(parser_tokens: usize) -> Self {
        Self {
            parser_tokens,
            ..Self::default()
        }
    }
}
pub struct DocumentLoadProgress {
    pub body_finished: bool,
    pub made_progress: bool,
    /// Appending speculative input while paused makes loading progress but
    /// does not change DOM or invalidate the rendering lifecycle.
    pub parser_made_progress: bool,
    /// The parser still has buffered tokens, or the byte budget was exhausted
    /// while the stream remained readable. The embedder can run another
    /// parser task before spending a rendering opportunity on the partial DOM.
    pub immediate_work_pending: bool,
    pub parser: HTMLParserResult,
}
