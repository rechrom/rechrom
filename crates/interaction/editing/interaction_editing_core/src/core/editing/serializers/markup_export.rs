// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! markup_accumulator.cc:702-785, serialization.cc:228-327,783-949,
//! frame_selection.cc:1307-1329. Only the encoded markup leaves the view.
use super::selection_markup::MarkupStyleQueries;
use layout::{result::LayoutOutput, values::DOMSelection};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ResolveUrls {
    #[default]
    None,
    All,
    NonLocal,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SerializationType {
    #[default]
    Html,
    Xml,
}
#[derive(Clone, Copy, Debug)]
pub struct CreateMarkupOptions {
    pub resolve_urls: ResolveUrls,
    pub serialization: SerializationType,
    pub annotate_for_interchange: bool,
    pub convert_blocks_to_inlines: bool,
    pub for_markup_sanitization: bool,
    pub skip_unselectable_content: bool,
    pub ignore_css_text_transforms: bool,
}
impl Default for CreateMarkupOptions {
    fn default() -> Self {
        Self {
            resolve_urls: ResolveUrls::None,
            serialization: SerializationType::Html,
            annotate_for_interchange: false,
            convert_blocks_to_inlines: false,
            for_markup_sanitization: false,
            skip_unselectable_content: false,
            ignore_css_text_transforms: false,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SerializationError {
    InvalidRange,
    MissingStyle,
    MissingLayout,
    UnsupportedResource,
}

/// The node index belongs to this document's arena for this call only.
pub struct MarkupNodeContext<'a> {
    pub document: &'a dom::Document,
    pub node: usize,
    pub resolve_urls: ResolveUrls,
}

#[derive(Clone, Copy)]
pub enum MarkupRangeSource {
    Selection {
        selection: DOMSelection,
        constraining_ancestor: Option<u64>,
    },
    StagingBody {
        body: usize,
    },
}

pub struct MarkupRangeContext<'a> {
    pub document: &'a dom::Document,
    pub layout: LayoutOutput<'a>,
    pub styles: &'a dyn MarkupStyleQueries,
    pub source: MarkupRangeSource,
    pub options: CreateMarkupOptions,
}

pub type MarkupRangeResult = Result<Vec<u16>, SerializationError>;

// Kept: one editor-selected writer serves clipboard, drag, paragraph moves
// and the importer's staging document. Plain nodes need no layout update.
pub trait IMarkupExportEngine {
    fn SerializeNode(&self, context: &MarkupNodeContext<'_>) -> Vec<u16>;
    fn SerializeRange(&self, context: &MarkupRangeContext<'_>) -> MarkupRangeResult;
}
