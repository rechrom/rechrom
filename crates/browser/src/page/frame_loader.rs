//! The Page side of FrameLoader / DocumentLoader for every frame. The drive
//! of a frame's `LoaderEngine` (DocumentLoader::CommitNavigation, a loader
//! task turn's Advance and its failure report, the about:/srcdoc start) is
//! the Loader's `loader::frame_loader`; each frame answers it through its
//! `loader::frame_loader::FrameLoaderClient`: `PageLoaderHost` (opening.rs:
//! browser-driven navigation through PageClient, session history, the
//! Page's Window and interaction owners) and `FrameLoaderHost`
//! (local_frame_navigation.rs: owner element, parent FetchContext, the
//! owner's load event). What stays here is frame-tree wiring: the parser
//! services over a frame's FrameDocument and its committed URL.
use super::*;
pub(super) use loader::frame_loader::{AdvanceLoader, RecordLoadFailure, RouteLoaderEffects};
use loader::LoaderDocumentServices;
use script_runner::{LoaderScriptServices, ParserServices};

/// The committed Document's parser services, for any frame: its
/// ResourceFetcher, its Window's script services (none without scripting),
/// and HTMLLinkElement's render-blocking media evaluation over the frame's
/// ConstraintSpace with the Page's color-scheme and forced-colors state (the
/// same evaluator style resolution uses).
pub(super) fn FrameDocumentServices(
    document: Rc<RefCell<DOM>>,
    resources: Rc<DocumentResourceFetcher>,
    scripts: Option<LoaderScriptServices>,
    frame: Weak<super::local_frame::LocalFrame>,
    constraints: Rc<RefCell<ConstraintSpace>>,
) -> LoaderDocumentServices {
    LoaderDocumentServices {
        document,
        parser: Box::new(ParserServices {
            resources,
            scripts,
            render_blocking_media_matches: Rc::new(move |condition| {
                let Some(page) = frame.upgrade().and_then(|frame| frame.Page()) else {
                    return false;
                };
                let constraints = constraints.borrow();
                let values = crate::page::lifecycle::style_step::MediaValuesForLayout(
                    &constraints,
                    page.preferred_color_scheme.get(),
                    page.forced_colors.get(),
                );
                let evaluator =
                    style::parsed_style_sheet::CachedMediaQueryEvaluator::FromCachedData(&values);
                let queries = style::parser::media_query_parser::ParseMediaQuerySet(condition);
                evaluator.EvalSet(&queries)
            }),
        }),
    }
}

impl FrameDocument {
    /// DocumentLoader::CommitNavigation's document step for any frame: the
    /// Document takes its committed navigation token and its
    /// ResourceFetcher (FrameFetchContext) the committed URL.
    pub(super) fn CommitNavigationDocumentURL(&self, url: &str) {
        self.document
            .borrow()
            .GetDocument()
            .CommitNavigationDocumentToken();
        if let Some(resources) = self.Resources() {
            resources.SetDocumentURL(url.to_owned());
        }
    }
}
