//! Editing imports detached fragments into the caller's live document.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! serialization.cc:468-527,783-949, clipboard_commands.cc:512-554.
use super::{
    markup_sanitization::MarkupSanitizationHost,
    selection_markup::{FragmentError, RetainedFragment},
};
use crate::core::editing::{
    editing_event_dispatch::EditingEventDispatch, editing_owners::InteractionDocument,
};
use std::{ops::Range, rc::Rc};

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
    pub document: &'a InteractionDocument,
    pub markup: &'a [u16],
    pub source: MarkupSource<'a>,
    /// The selected writer for the staging document's stabilization passes.
    pub exporter: Option<&'a dyn super::markup_export::IMarkupExportEngine>,
}

/// None leaves the caller free to try another representation, such as text.
pub type MarkupImportResult = Result<Option<RetainedFragment>, FragmentError>;

// Kept: one replaceable importer serves insertion, paste, drop and
// serialized paragraph moves without selecting a parser in the editing base.
pub trait IMarkupImportEngine {
    fn Import(&self, context: &MarkupImportContext<'_>) -> MarkupImportResult;
}

impl dyn EditingEventDispatch + '_ {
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
            document,
            markup,
            source,
            exporter: self.MarkupExportEngine(),
        })?;
        if fragment
            .as_ref()
            .is_some_and(|f| !Rc::ptr_eq(document, &f.document) || !f.IsCurrent())
        {
            return Err(FragmentError::DocumentChanged);
        }
        Ok(fragment)
    }
}
