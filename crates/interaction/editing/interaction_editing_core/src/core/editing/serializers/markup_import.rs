//! Editing requests detached fragments from the current document host.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! serialization.cc:468-527,783-949, clipboard_commands.cc:512-554.
use super::{
    markup_sanitization::MarkupSanitizationHost,
    selection_markup::{FragmentError, RetainedFragment},
};
use crate::core::editing::{
    editing_event_dispatch::EditingEventDispatch, editing_owners::InteractionDocument,
};
use std::ops::Range;

/// The caller fixes the parser policy. Only sanitized imports have a staging
/// lifecycle, a selected UTF-16 range within the source and a base URL.
pub enum MarkupSource<'a> {
    InsertHTML,
    ClipboardImage,
    Sanitized {
        host: &'a dyn MarkupSanitizationHost,
        offsets: Range<usize>,
        base_url: &'a str,
    },
}

pub struct MarkupImportContext<'a> {
    document: &'a InteractionDocument,
    pub markup: &'a [u16],
    pub source: MarkupSource<'a>,
    /// The selected writer for the staging document's stabilization passes.
    exporter: Option<&'a dyn super::markup_export::IMarkupExportEngine>,
    dispatch: &'a dyn EditingEventDispatch,
}

impl MarkupImportContext<'_> {
    pub fn RequestFragment(&self) -> MarkupImportResult {
        self.dispatch.CreateFragment(
            self.document,
            FragmentSource::Markup {
                markup: self.markup,
                source: &self.source,
                exporter: self.exporter,
            },
        )
    }
}

/// One synchronous request. Only the document host allocates detached nodes.
/// URLs move into the anchor. Text and markup borrow the caller's UTF-16.
pub enum FragmentSource<'a> {
    Markup {
        markup: &'a [u16],
        source: &'a MarkupSource<'a>,
        exporter: Option<&'a dyn super::markup_export::IMarkupExportEngine>,
    },
    Text {
        context: &'a super::serialization::TextFragmentContext<u64>,
        text: &'a [u16],
    },
    Image(&'a str),
    HorizontalRule(&'a str),
    Link {
        url: String,
        label: &'a [u16],
    },
}

/// The destination is the original document root, even if the same frame
/// has navigated during dispatch. Leaving the reply untouched declines the
/// representation. The caller never invokes a local parser as a fallback.
pub struct FragmentMutation<'a> {
    pub identity: u128,
    pub source: FragmentSource<'a>,
    /// Only the arena-qualified root handle crosses the boundary.
    pub result: &'a mut Result<Option<dom::Node>, FragmentError>,
}

/// None leaves the caller free to try another representation, such as text.
pub type MarkupImportResult = Result<Option<RetainedFragment>, FragmentError>;

// Kept: one replaceable importer serves insertion, paste, drop and
// serialized paragraph moves without selecting a parser in the editing base.
pub trait IMarkupImportEngine {
    fn Import(&self, context: &MarkupImportContext<'_>) -> MarkupImportResult;
}

impl dyn EditingEventDispatch + '_ {
    pub fn CreateFragment(
        &self,
        document: &InteractionDocument,
        source: FragmentSource<'_>,
    ) -> MarkupImportResult {
        let identity = {
            let owner = document.borrow();
            let native = owner.GetDocument();
            if !native.IsActive() {
                return Err(FragmentError::DocumentChanged);
            }
            native.RootHandle().Identity()
        };
        let mut result = Ok(None);
        self.EmitFragment(FragmentMutation {
            identity,
            source,
            result: &mut result,
        });
        let Some(root) = result? else { return Ok(None) };
        let fragment = RetainedFragment { root };
        if !fragment.IsCurrent(document) {
            return Err(FragmentError::DocumentChanged);
        }
        Ok(Some(fragment))
    }

    pub fn ImportMarkup(
        &self,
        document: &InteractionDocument,
        markup: &[u16],
        source: MarkupSource<'_>,
    ) -> MarkupImportResult {
        let Some(engine) = self.MarkupImportEngine() else {
            return Ok(None);
        };
        let fragment = engine.Import(&MarkupImportContext {
            dispatch: self,
            document,
            markup,
            source,
            exporter: self.MarkupExportEngine(),
        })?;
        if fragment
            .as_ref()
            .is_some_and(|f| !f.IsCurrent(document))
        {
            return Err(FragmentError::DocumentChanged);
        }
        Ok(fragment)
    }
}
